//! Поиск по проекту в окошке посреди экрана: ищет по мере набора, найденные строки - списком,
//! под ним - предпросмотр. Предпросмотр - настоящий редактор файла выбранной строки: файл,
//! не открытый во вкладке, открывается временной вкладкой предпросмотра, как в IDEA. Она
//! закрывается вместе с окошком, если в ней ничего не правили, и остаётся обычной вкладкой,
//! если правили или файл открыт двойным нажатием.

use std::{
    collections::HashSet,
    ffi::OsStr,
    fs,
    io::{BufRead, BufReader},
    os::unix::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{ChildStdout, Command as Process, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use pepe_core::{Command, Cursor, Query};
use winit::keyboard::{Key, NamedKey};

use super::{App, Event, Follow, pointer::Clicks, prompt::Ask};
use crate::process::LOCAL;

/// Наибольшее число найденных строк в списке.
const LINES: usize = 1000;
/// Пауза после набранной буквы: поиск начинается, когда набор затих.
const SETTLE: Duration = Duration::from_millis(120);
/// Сколько прошлых поисков помнит кэш найденного: он сбрасывается любым изменением на диске.
const SEARCHES: usize = 16;
/// Сколько знаков строки вокруг найденного остаётся в списке.
const AROUND: usize = 200;
/// Файл крупнее этого не просматривается.
const BIG: u64 = 2 << 20;

/// Найденная строка.
#[derive(Clone)]
pub struct Line {
    pub(super) path: PathBuf,
    /// Путь от корня проекта.
    pub(super) name: String,
    pub(super) line: usize,
    /// Столбец начала найденного в строке файла, в символах.
    pub(super) column: usize,
    /// Строка без отступа и где в ней найденное: начало и конец в символах.
    pub(super) text: String,
    pub(super) found: (usize, usize),
    /// Цвета подсветки синтаксиса строки: участки в байтах от начала `text`.
    pub(super) colors: Vec<crate::syntax::Span>,
}

/// Вкладка, показанная в предпросмотре, и что было до окошка.
pub(super) struct Peek {
    /// Вкладка, показанная до открытия окошка: к ней редактор вернётся при закрытии.
    pub(super) from: Option<PathBuf>,
    /// Временная вкладка предпросмотра: файл, который открыл предпросмотр.
    pub(super) temporary: Option<PathBuf>,
    /// Клавиши у редактора предпросмотра, а не у строки ввода.
    pub(super) focused: bool,
    /// Идёт протяжка выделения в предпросмотре.
    pub(super) dragging: bool,
    /// Нажатия подряд в одно место предпросмотра.
    clicks: Clicks<Cursor>,
}

/// Найденное прошлым поиском: искомое, строки, было ли их больше и близкое имя из проекта,
/// если не нашлось ничего.
#[derive(Clone)]
struct Searched {
    query: String,
    lines: Arc<[Line]>,
    more: bool,
    guess: Option<String>,
}

/// Состояние окошка поиска по проекту.
#[derive(Default)]
pub(super) struct Grep {
    pub(super) lines: Arc<[Line]>,
    /// Выбранная строка.
    pub(super) picked: usize,
    pub(super) scroll: crate::scroll::List,
    /// Найдено больше, чем показано.
    pub(super) more: bool,
    /// Поиск идёт.
    pub(super) busy: bool,
    /// Искомое, к которому относится список, и искомое поиска в работе.
    pub(super) query: String,
    pending: String,
    /// Список мог устареть: диск менялся после поиска.
    stale: bool,
    /// Найденное прошлыми поисками: искомое, строки и было ли их больше; последний - в конце.
    searches: Vec<Searched>,
    /// Нажатия на строку списка: второе на ту же строку подряд открывает её.
    clicks: Clicks<usize>,
    /// Номер последнего запроса: поток с другим номером свой ответ не присылает.
    latest: Arc<AtomicU64>,
    /// Срок, когда затих набор и поиск искомого `pending` начинается.
    pub(super) due: Option<Instant>,
    /// Предпросмотр, пока окошко открыто.
    pub(super) peek: Option<Peek>,
    /// Файлы, открытые предпросмотром и ещё читающиеся: вкладкой встанет только тот, что к
    /// приходу ещё показан предпросмотром.
    pub(super) loading: HashSet<PathBuf>,
    /// Ничего не нашлось, а в проекте есть близкое имя: возможно, искали его.
    pub(super) guess: Option<String>,
}

/// Строка списка окошка: файл (номер его первой найденной строки и сколько их) или
/// найденная строка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Entry {
    File(usize, usize),
    Hit(usize),
}

/// Строки списка по найденным строкам в файлах `paths` (по порядку, строки одного файла
/// подряд): перед строками каждого файла - строка файла.
pub(super) fn entries<'a>(paths: impl Iterator<Item = &'a Path>) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut last: Option<(&Path, usize)> = None;
    for (index, path) in paths.enumerate() {
        match last {
            Some((file, header)) if file == path => {
                if let Entry::File(_, count) = &mut entries[header] {
                    *count += 1;
                }
            }
            _ => {
                last = Some((path, entries.len()));
                entries.push(Entry::File(index, 1));
            }
        }
        entries.push(Entry::Hit(index));
    }

    entries
}

impl Grep {
    /// Строки списка окошка.
    pub(super) fn entries(&self) -> Vec<Entry> {
        entries(self.lines.iter().map(|line| line.path.as_path()))
    }

    /// Строка `entry` окошка: файл с числом найденного или найденная строка с подсветкой.
    pub(super) fn row(&self, entry: Entry) -> crate::paint::GrepRow<'_> {
        match entry {
            Entry::File(first, count) => {
                let name = &self.lines[first].name;
                let (dir, file) = name.rsplit_once('/').unwrap_or(("", name));

                crate::paint::GrepRow::File {
                    name: file,
                    dir,
                    count,
                }
            }
            Entry::Hit(index) => {
                let line = &self.lines[index];

                crate::paint::GrepRow::Hit {
                    line: line.line,
                    text: &line.text,
                    colors: &line.colors,
                    found: line.found,
                }
            }
        }
    }

    /// Номер строки списка с найденной строкой `index`.
    pub(super) fn entry_of(entries: &[Entry], index: usize) -> usize {
        (entries.iter())
            .position(|&entry| entry == Entry::Hit(index))
            .unwrap_or(0)
    }

    /// Сводка в поле запроса; `typed` - набрано ли что-то.
    pub(super) fn status(&self, typed: bool) -> String {
        let files = self.entries().len() - self.lines.len();
        match (self.busy, self.lines.len()) {
            (true, _) => "ищу…".to_owned(),
            (_, 0) if !typed => String::new(),
            (_, 0) => "нет совпадений".to_owned(),
            (_, count) => format!(
                "{count}{} {} · {files} {}",
                if self.more { "+" } else { "" },
                crate::util::plural(count, ["совпадение", "совпадения", "совпадений"]),
                crate::util::plural(files, ["файл", "файла", "файлов"]),
            ),
        }
    }

    /// Надпись на месте пустого списка; `typed` - набрано ли что-то.
    pub(super) fn empty(&self, typed: bool) -> &'static str {
        match (self.busy, typed) {
            (true, _) => "ищу…",
            (_, false) => "что искать: текст в файлах проекта",
            (_, true) => "ничего не найдено",
        }
    }

    /// Файлы на диске изменились: найденное могло устареть.
    pub(super) fn mark_stale(&mut self) {
        self.searches.clear();
        // Показанный список остаётся, но то же искомое при следующем открытии ищется заново.
        self.stale = true;
    }

    /// Проект сменился: найденное и прошлые поиски забываются, поиск в работе отменяется.
    pub(super) fn clear(&mut self) {
        self.reset();
        let (latest, peek) = (Arc::clone(&self.latest), self.peek.take());
        *self = Self {
            latest,
            peek,
            ..Self::default()
        };
    }

    /// Поиск в работе отменяется, а найденное и выбранная строка остаются - окошко, открытое
    /// снова без выделения, показывает их же.
    pub(super) fn reset(&mut self) {
        self.latest.fetch_add(1, Ordering::Relaxed);
        self.busy = false;
    }
}

impl App {
    /// Открыто окошко поиска по проекту.
    pub(super) fn grepping(&self) -> bool {
        self.find.asking(&[Ask::Grep])
    }

    /// Клавиши у редактора предпросмотра.
    pub(super) fn peeking(&self) -> bool {
        self.grepping()
            && self
                .find
                .grep
                .peek
                .as_ref()
                .is_some_and(|peek| peek.focused)
    }

    /// Окошко открылось: запоминается показанная вкладка.
    pub(super) fn start_peek(&mut self) {
        if self.find.grep.peek.is_none() {
            let from = (self.tabs.get(self.active)).map(|editor| editor.buffer().path().to_owned());
            self.find.grep.peek = Some(Peek {
                from,
                temporary: None,
                focused: false,
                dragging: false,
                clicks: Clicks::default(),
            });
        }
    }

    /// Окошко закрывается, показывается вкладка, бывшая до него: переход к выбранному месту,
    /// если он есть, пойдёт уже от неё и попадёт в историю. `keep` - выбранный файл открыт
    /// насовсем: временная вкладка остаётся обычной. Иначе временная вкладка без правок
    /// закрывается.
    pub(super) fn end_peek(&mut self, keep: bool) {
        let Some(peek) = self.find.grep.peek.take() else {
            return;
        };
        if keep && let Some(path) = &peek.temporary {
            self.find.grep.loading.remove(path);
        }
        if let Some(index) = (peek.temporary.as_ref())
            .filter(|_| !keep)
            .and_then(|path| self.tab_of(path))
            .filter(|&index| !self.tabs[index].is_dirty())
        {
            self.remove_tab(index);
        }
        if let Some(index) = peek.from.as_ref().and_then(|path| self.tab_of(path)) {
            self.panes.focus(&mut self.active, index);
        }
        self.settle();
    }

    /// Показывает в предпросмотре файл выбранной строки: открытый - его вкладкой, иначе
    /// временной вкладкой предпросмотра, прежняя временная без правок закрывается.
    fn peek_line(&mut self) {
        let Some(line) = self.find.grep.lines.get(self.find.grep.picked) else {
            return;
        };
        let (path, start, end) = (
            line.path.clone(),
            Cursor {
                line: line.line,
                column: line.column,
            },
            Cursor {
                line: line.line,
                column: line.column + line.found.1 - line.found.0,
            },
        );
        let Some(peek) = &mut self.find.grep.peek else {
            return;
        };
        peek.focused = false;
        let stale = peek.temporary.take_if(|temporary| *temporary != path);
        if let Some(index) = stale
            .as_ref()
            .and_then(|stale| self.tab_of(stale))
            .filter(|&index| !self.tabs[index].is_dirty())
        {
            self.remove_tab(index);
        }
        self.find.peek_at = Some((path.clone(), start, end));
        match self.tab_of(&path) {
            Some(index) => {
                self.panes.focus(&mut self.active, index);
                self.settle();
                self.place_peek();
            }
            None => {
                if let Some(peek) = &mut self.find.grep.peek {
                    peek.temporary = Some(path.clone());
                }
                self.open_file(path.clone());
                self.find.grep.loading.insert(path);
            }
        }
        self.redraw();
    }

    /// Ставит предпросмотр на найденное: оно выделено, строка - в трети области сверху.
    pub(super) fn place_peek(&mut self) {
        let shown = (self.tabs.get(self.active)).map(|editor| editor.buffer().path().to_owned());
        let Some((_, start, end)) = self
            .find
            .peek_at
            .take_if(|(path, ..)| Some(&*path) == shown.as_ref())
        else {
            return;
        };
        self.apply_silently(
            Command::Place {
                cursor: start,
                select: false,
            },
            Follow::Stay,
        );
        self.apply_silently(
            Command::Place {
                cursor: end,
                select: true,
            },
            Follow::Stay,
        );
        let rows = self.peek_rows() as f64;
        if let Some(editor) = self.tabs.get_mut(self.active) {
            let row = editor.row_of(start.line) as f64;
            editor.apply(Command::Scroll(row - (rows / 3.0).floor() - editor.top()));
            editor.apply(Command::Shift(-editor.left()));
        }
        self.redraw();
    }

    /// Стоит ли указатель над предпросмотром.
    pub(super) fn over_peek(&mut self) -> bool {
        let Some((area, scale)) = self.pane_frame() else {
            return false;
        };
        let point = (self.mouse.at.x, self.mouse.at.y);

        self.grepping() && self.painter.over_preview(point, scale, area)
    }

    /// Сколько строк видно в предпросмотре и ширина его области, пока окошко открыто.
    pub(super) fn peek_view(&mut self) -> Option<(usize, usize)> {
        if !self.grepping() {
            return None;
        }
        let (area, scale) = self.pane_frame()?;
        let crate::paint::Area { width, height, .. } = self.painter.peek_area(scale, area)?;

        Some(((height / crate::paint::line_height(scale)).max(1), width))
    }

    /// Сколько строк текста видно в предпросмотре.
    pub(super) fn peek_rows(&mut self) -> usize {
        let Some((area, scale)) = self.pane_frame() else {
            return 1;
        };

        let line = crate::paint::line_height(scale);

        (self.painter.peek_area(scale, area)).map_or(1, |peek| (peek.height / line).max(1))
    }

    /// Сколько строк списка видно в окошке.
    pub(super) fn finder_page(&mut self) -> usize {
        let Some((area, scale)) = self.pane_frame() else {
            return 1;
        };

        let modal = self.listing_modal();
        let count = self.find.hits.len();

        self.painter.finder_page(scale, area, (modal, count))
    }

    /// Место в тексте предпросмотра под указателем (граница символов) и символ под ним.
    pub(super) fn peek_spot(&mut self) -> (Option<Cursor>, Option<Cursor>) {
        let mut found = || {
            let (area, scale) = self.pane_frame()?;
            let crate::paint::Area {
                left, top, height, ..
            } = self.painter.peek_area(scale, area)?;
            let editor = self.tabs.get(self.active)?;
            let (x, y) = (self.mouse.at.x - left as f64, self.mouse.at.y - top as f64);

            Some(self.painter.peek_locate((x, y), height, scale, editor))
        };

        found().unwrap_or((None, None))
    }

    /// Нажатие мыши при открытом окошке: строка списка выбирается (второе подряд открывает
    /// её), в предпросмотре ставится курсор, нажатие мимо окошка закрывает его. `true` - нажатие
    /// досталось окошку.
    pub(super) fn grep_click(&mut self) -> bool {
        let Some((area, scale)) = self.pane_frame() else {
            return false;
        };
        let point = (self.mouse.at.x, self.mouse.at.y);
        let entries = self.find.grep.entries();
        let top = self.find.grep.scroll.top();
        let at = (self.mouse.zone == super::Zone::Pane)
            .then(|| (self.painter).finder_at(point, scale, (area, false, entries.len()), top))
            .flatten();
        // Строка файла выбирает его первую найденную строку.
        let at = at.map(|row| {
            row.map(|row| match entries.get(row) {
                Some(Entry::File(first, _) | Entry::Hit(first)) => *first,
                None => usize::MAX,
            })
        });
        let over_peek = self.painter.over_preview(point, scale, area);
        match at {
            _ if over_peek && self.mouse.zone == super::Zone::Pane => return self.peek_click(),
            // В пустом списке стоит подсказка о близком имени: нажатие ищет его.
            Some(Some(_)) if self.find.grep.lines.is_empty() && self.find.grep.guess.is_some() => {
                self.take_guess();
            }
            // Щелчок под коротким списком строку не выбирает.
            Some(Some(index)) if index >= self.find.grep.lines.len() => {}
            Some(Some(index)) => {
                if self.find.grep.clicks.press(Instant::now(), index) > 1 {
                    self.find.grep.clicks.reset();
                    self.open_line(index, false);
                } else {
                    let page = self.finder_page();
                    self.pick_line(index, page);
                }
            }
            // Нажатие в строку ввода возвращает ей клавиши.
            Some(None) => {
                if let Some(peek) = &mut self.find.grep.peek {
                    peek.focused = false;
                }
                self.redraw();
            }
            None => {
                self.dismiss();

                return false;
            }
        }

        true
    }

    /// Нажатие в предпросмотре - как в редакторе: курсор встаёт под указатель (с Shift -
    /// выделение до него) и начинается протяжка; второе нажатие подряд в то же место выделяет
    /// слово, третье - строку. Клавиши переходят к предпросмотру.
    fn peek_click(&mut self) -> bool {
        let (Some(cursor), letter) = self.peek_spot() else {
            return true;
        };
        let now = Instant::now();
        let Some(peek) = &mut self.find.grep.peek else {
            return true;
        };
        let clicks = peek.clicks.press(now, cursor);
        (peek.focused, peek.dragging) = (true, clicks == 1);
        match (clicks, letter) {
            (3.., _) => self.select_line(cursor.line),
            (2, Some(letter)) => self.apply_silently(Command::SelectWord(letter), Follow::Stay),
            _ => {
                let select = self.mouse.modifiers.shift_key();
                self.apply_silently(Command::Place { cursor, select }, Follow::Stay);
            }
        }
        self.redraw();

        true
    }

    /// Указатель двинулся при зажатой кнопке в предпросмотре: выделение тянется за ним.
    pub(super) fn peek_drag(&mut self) {
        if !self
            .find
            .grep
            .peek
            .as_ref()
            .is_some_and(|peek| peek.dragging)
        {
            return;
        }
        if let (Some(cursor), _) = self.peek_spot() {
            self.apply_silently(
                Command::Place {
                    cursor,
                    select: true,
                },
                Follow::Stay,
            );
        }
    }

    /// Кнопка мыши отпущена: протяжка в предпросмотре закончена.
    pub(super) fn peek_release(&mut self) {
        if let Some(peek) = &mut self.find.grep.peek {
            peek.dragging = false;
        }
    }

    /// Текст окошка изменился: после паузы набора ищется заново.
    pub(super) fn grep(&mut self) {
        let Some(text) = (self.find.prompt.as_ref())
            .filter(|prompt| prompt.ask == Ask::Grep)
            .map(|prompt| prompt.field.text.clone())
        else {
            return;
        };
        self.start_peek();
        self.find.grep.due = None;
        // Окошко открыто снова с прежним искомым: список уже есть, выбранная строка на месте.
        if text == self.find.grep.query && !self.find.grep.busy && !self.find.grep.stale {
            self.peek_line();
            return self.redraw();
        }
        self.find.grep.guess = None;
        // Это уже искали, и диск с тех пор не менялся: список берётся из кэша.
        if let Some(at) = (self.find.grep.searches.iter()).position(|found| found.query == text) {
            self.find.grep.latest.fetch_add(1, Ordering::Relaxed);
            // Взятый из кэша поиск - снова последний: вытесняется давно не нужный.
            let searched = self.find.grep.searches.remove(at);
            self.find.grep.searches.push(searched.clone());
            let Searched {
                query,
                lines,
                more,
                guess,
            } = searched;
            (
                self.find.grep.lines,
                self.find.grep.more,
                self.find.grep.busy,
            ) = (lines, more, false);
            self.find.grep.guess = guess;
            self.find.grep.picked = 0;
            self.find.grep.scroll.reset();
            (self.find.grep.query, self.find.grep.stale) = (query, false);
            self.peek_line();
            return self.redraw();
        }
        self.find.grep.latest.fetch_add(1, Ordering::Relaxed);
        if text.is_empty() {
            (
                self.find.grep.lines,
                self.find.grep.more,
                self.find.grep.busy,
            ) = (Arc::default(), false, false);
            self.find.grep.query.clear();
            return self.redraw();
        }
        // Список прежнего искомого к новому не относится: он убирается сразу.
        (
            self.find.grep.lines,
            self.find.grep.more,
            self.find.grep.picked,
        ) = (Arc::default(), false, 0);
        self.find.grep.scroll.reset();
        self.find.grep.busy = true;
        self.find.grep.pending = text;
        self.find.grep.due = Some(Instant::now() + SETTLE);
        self.redraw();
    }

    /// Набор затих: поиск искомого `pending` уходит в фоновый поток.
    pub(super) fn grep_due(&mut self) {
        if !self.grepping() {
            return;
        }
        let (text, id) = (
            self.find.grep.pending.clone(),
            self.find.grep.latest.load(Ordering::Relaxed),
        );
        let (root, proxy, latest) = (
            self.tree.root().to_owned(),
            self.proxy.clone(),
            self.find.grep.latest.clone(),
        );
        let enabled = self.settings.languages;
        thread::spawn(move || {
            // Набрано новое искомое: этот поиск бросает работу на любом шаге.
            let stale = || latest.load(Ordering::Relaxed) != id;
            let (mut lines, more) = search(&root, &text, &stale);
            // Не нашлось ничего - возможно, в искомом опечатка: ближайшее имя из проекта.
            let guess = (lines.is_empty() && !stale())
                .then(|| guess(&root, &text, &stale))
                .flatten();
            if stale() {
                return;
            }
            tint(&mut lines, &enabled);
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Grepped(id, lines, more, guess));
        });
    }

    /// Ответ поиска номер `id`; устаревший отбрасывается.
    pub(super) fn grepped(&mut self, id: u64, lines: Vec<Line>, more: bool, guess: Option<String>) {
        if id != self.find.grep.latest.load(Ordering::Relaxed) {
            return;
        }
        let lines: Arc<[Line]> = lines.into();
        self.find.grep.guess = guess.clone();
        (
            self.find.grep.lines,
            self.find.grep.more,
            self.find.grep.busy,
        ) = (Arc::clone(&lines), more, false);
        self.find.grep.picked = 0;
        self.find.grep.scroll.reset();
        self.find.grep.query = std::mem::take(&mut self.find.grep.pending);
        self.find.grep.stale = false;
        let searches = &mut self.find.grep.searches;
        if searches.len() >= SEARCHES {
            searches.remove(0);
        }
        searches.push(Searched {
            query: self.find.grep.query.clone(),
            lines,
            more,
            guess,
        });
        self.peek_line();
        self.redraw();
    }

    /// Клавиша списка в окошке: стрелки и страницы выбирают строку, Enter открывает её.
    /// `false` - клавиша не для списка, она правит текст поиска.
    pub(super) fn grep_key(&mut self, key: &Key, page: usize) -> bool {
        let count = self.find.grep.lines.len();
        let step = match key {
            Key::Named(NamedKey::ArrowDown) => 1,
            Key::Named(NamedKey::ArrowUp) => -1,
            Key::Named(NamedKey::PageDown) => page as isize,
            Key::Named(NamedKey::PageUp) => -(page as isize),
            Key::Named(NamedKey::Enter)
                if self.find.grep.lines.is_empty() && self.find.grep.guess.is_some() =>
            {
                self.take_guess();

                return true;
            }
            Key::Named(NamedKey::Enter) => {
                self.open_line(self.find.grep.picked, self.mouse.modifiers.shift_key());

                return true;
            }
            _ => return false,
        };
        if count > 0 {
            let picked = (self.find.grep.picked as isize + step).clamp(0, count as isize - 1);
            self.pick_line(picked as usize, page);
        }

        true
    }

    /// Выбирает строку `index` списка; список прокручивается, чтобы она была видна среди
    /// `page` видимых.
    pub(super) fn pick_line(&mut self, index: usize, page: usize) {
        self.find.grep.picked = index;
        let row = Grep::entry_of(&self.find.grep.entries(), index);
        self.find.grep.scroll.show(row, page);
        self.peek_line();
        self.redraw();
    }

    /// Ищет подсказанное близкое имя вместо набранного.
    fn take_guess(&mut self) {
        let Some(guess) = self.find.grep.guess.take() else {
            return;
        };
        if let Some(prompt) = &mut self.find.prompt {
            prompt.field.set(guess);
        }
        self.grep();
    }

    /// Открывает найденную строку `index` и закрывает окошко; файл остаётся открытым, с `aside` -
    /// в соседней панели.
    pub(super) fn open_line(&mut self, index: usize, aside: bool) {
        let Some(line) = self.find.grep.lines.get(index) else {
            return;
        };
        let (path, place) = (
            line.path.clone(),
            Cursor {
                line: line.line,
                column: line.column,
            },
        );
        self.end_peek(true);
        self.dismiss();
        match aside {
            true => self.go_aside(path, Some(place), false),
            false => self.go(path, Some(place)),
        }
    }
}

/// Раскрашивает найденные строки по языкам их файлов, если модуль языка включён (`enabled`):
/// каждая строка разбирается отдельно, без остального файла.
fn tint(lines: &mut [Line], enabled: &[bool]) {
    for line in lines {
        line.colors = colors_of(&line.path, &line.text, enabled);
    }
}

/// Цвета подсветки строки `text` файла `path`, разобранной отдельно от файла, если модуль его
/// языка включён (`enabled`): участки в байтах от начала строки.
pub(super) fn colors_of(path: &Path, text: &str, enabled: &[bool]) -> Vec<crate::syntax::Span> {
    use crate::syntax::{Language, preview_colors};
    let Some(language) = Language::of(path).filter(|language| enabled[language.module()]) else {
        return Vec::new();
    };
    // Код PHP без открывающего тега грамматика считает текстом страницы.
    let prefix = if language == Language::Php {
        "<?php "
    } else {
        ""
    };
    let source = format!("{prefix}{text}");
    let Some(colors) = preview_colors(language, source.as_bytes()) else {
        return Vec::new();
    };
    let shift = prefix.len() as u32;
    let first = colors.into_iter().next().unwrap_or_else(|| Arc::new([]));

    (first.iter().copied())
        .filter(|&(start, ..)| start >= shift)
        .map(|(start, end, class)| (start - shift, end - shift, class))
        .collect()
}

/// Строки проекта `root`, где есть `text`, и есть ли их больше показанных. В репозитории git
/// отслеживаемые файлы просматривает `git grep` (параллельно и с учётом `.gitignore`),
/// неотслеживаемые - сам редактор; без git - обход каталогов.
/// `stale` - поиск устарел: работа бросается.
fn search(root: &Path, text: &str, stale: &(dyn Fn() -> bool + Sync)) -> (Vec<Line>, bool) {
    let query = Query::new(text);
    // `git grep` идёт, пока перечисляются неотслеживаемые файлы.
    let (lines, untracked) = thread::scope(|scope| {
        let grepping = scope.spawn(|| tracked(root, text, &query, stale));
        let listed = ["ls-files", "-o", "--exclude-standard", "-z"];
        let untracked = crate::git::output(root, &listed, LOCAL).ok();

        (grepping.join().unwrap_or_default(), untracked)
    });
    let Some(untracked) = untracked else {
        let mut files = Vec::new();
        super::prompt::walk(root, Path::new(""), &mut files, stale);

        return limit(look_all(root, &files, &query, LINES + 1, stale));
    };
    let mut lines = lines;
    if lines.len() > LINES {
        return limit(lines);
    }
    let files = untracked
        .split(|&byte| byte == 0)
        .filter(|path| !path.is_empty());
    let files: Vec<PathBuf> = files
        .map(|file| PathBuf::from(OsStr::from_bytes(file)))
        .collect();
    let wanted = LINES + 1 - lines.len();
    lines.extend(look_all(root, &files, &query, wanted, stale));

    limit(lines)
}

/// Строки файлов `files` проекта `root`, где есть искомое: файлы делятся между потоками по
/// числу ядер, порядок файлов сохраняется. Поток бросает чтение, когда его кусок вместе с
/// предыдущими нашёл `wanted` строк: первые `wanted` строк по порядку файлов найдены целиком.
fn look_all(
    root: &Path,
    files: &[PathBuf],
    query: &Query,
    wanted: usize,
    stale: &(dyn Fn() -> bool + Sync),
) -> Vec<Line> {
    let threads = thread::available_parallelism().map_or(1, |count| count.get());
    let chunk = files.len().div_ceil(threads).max(1);
    let found: Vec<AtomicUsize> = (0..threads).map(|_| AtomicUsize::new(0)).collect();
    let found = &found;

    thread::scope(|scope| {
        let workers: Vec<_> = files
            .chunks(chunk)
            .enumerate()
            .map(|(place, part)| {
                let before = move || -> usize {
                    (found[..=place].iter())
                        .map(|count| count.load(Ordering::Relaxed))
                        .sum()
                };
                scope.spawn(move || {
                    part.iter()
                        .take_while(|_| !stale() && before() < wanted)
                        .flat_map(|file| {
                            let lines = look(root, file, query);
                            found[place].fetch_add(lines.len(), Ordering::Relaxed);

                            lines
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();

        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_default())
            .collect()
    })
}

/// Имя из проекта, ближайшее к искомому `text` с опечаткой: из слов отслеживаемых файлов,
/// начинающихся с тех же двух букв, - отличающееся не больше чем на одну правку на четыре
/// знака. Искомое не одним словом подсказки не получает. Слова читаются потоком, не больше
/// `WORDS` разных; `stale` - поиск устарел: `git grep` убивается.
fn guess(root: &Path, text: &str, stale: &(dyn Fn() -> bool + Sync)) -> Option<String> {
    let word = pepe_core::is_word;
    let length = text.chars().count();
    if length < 4 || !text.chars().all(word) {
        return None;
    }
    let head: String = text.chars().take(2).collect();
    let pattern = format!("\\b{head}[[:alnum:]_]*");
    let mut command = Process::new("git");
    command
        .arg("-C")
        .arg(root)
        .args(["grep", "-h", "-o", "-I", "-i", "-E", "-e", &pattern]);
    let limit = (length / 4).max(1);
    let mut words = HashSet::new();
    read_while_fresh(&mut command, stale, |output| {
        for word in BufReader::new(output).split(b'\n').map_while(Result::ok) {
            if stale() || words.len() >= WORDS {
                break;
            }
            let Ok(word) = String::from_utf8(word) else {
                continue;
            };
            if word != text && word.chars().count().abs_diff(length) <= limit {
                words.insert(word);
            }
        }
    })?;
    let wanted = crate::fuzzy::lower(text);

    words
        .into_iter()
        .map(|word| {
            (
                crate::fuzzy::distance(&wanted, &crate::fuzzy::lower(&word)),
                word,
            )
        })
        .filter(|&(distance, _)| distance <= limit)
        // Из равных по расстоянию и длине - первое по алфавиту: подсказка не меняется от
        // поиска к поиску.
        .min_by(|a, b| (a.0, a.1.len(), &a.1).cmp(&(b.0, b.1.len(), &b.1)))
        .map(|(_, word)| word)
}

/// Сколько разных слов читается для подсказки об опечатке.
const WORDS: usize = 100_000;

fn limit(mut lines: Vec<Line>) -> (Vec<Line>, bool) {
    let more = lines.len() > LINES;
    lines.truncate(LINES);

    (lines, more)
}

/// Строки отслеживаемых файлов от `git grep`, регистр - по правилу `query`. Чтение
/// останавливается на `LINES + 1` строке.
fn tracked(root: &Path, text: &str, query: &Query, stale: &(dyn Fn() -> bool + Sync)) -> Vec<Line> {
    let mut command = Process::new("git");
    command
        .arg("-C")
        .arg(root)
        .args(["grep", "-n", "-I", "--column", "-z", "-F", "--no-color"]);
    if !query.is_exact() {
        command.arg("-i");
    }
    command.arg("-e").arg(text);
    let mut lines = Vec::new();
    read_while_fresh(&mut command, stale, |output| {
        for row in BufReader::new(output).split(b'\n').map_while(Result::ok) {
            if stale() {
                break;
            }
            lines.extend(parse(root, &row, text.chars().count()));
            if lines.len() > LINES {
                break;
            }
        }
    });

    renumber(root, lines, query, stale)
}

/// Одиночный `\r` git переводом строки не считает, а редактор считает: строки файлов с ним
/// ищутся заново по тексту файла, на месте строк git.
fn renumber(
    root: &Path,
    lines: Vec<Line>,
    query: &Query,
    stale: &(dyn Fn() -> bool + Sync),
) -> Vec<Line> {
    let mut checked: Vec<(PathBuf, bool)> = Vec::new();
    let mut renumbered = Vec::with_capacity(lines.len());
    for line in lines {
        if stale() {
            break;
        }
        let known = checked.iter().find(|(path, _)| *path == line.path);
        if let Some((_, lone)) = known {
            if !lone {
                renumbered.push(line);
            }
            continue;
        }
        let small = fs::metadata(&line.path).is_ok_and(|meta| meta.len() <= BIG);
        let lone = small
            && fs::read(&line.path).is_ok_and(|bytes| {
                (bytes.windows(2)).any(|pair| pair[0] == b'\r' && pair[1] != b'\n')
            });
        checked.push((line.path.clone(), lone));
        match lone {
            true => renumbered.extend(look(root, Path::new(&line.name), query)),
            false => renumbered.push(line),
        }
    }

    renumbered
}

/// Запускает `command` в своей группе процессов и отдаёт его stdout в `read`. Пока `read`
/// читает, раз в `WATCH` проверяется `stale`: устаревший поиск убивает группу, даже если
/// программа ничего не печатает. По концу чтения группа завершается. `None` - не запустилась.
fn read_while_fresh(
    command: &mut Process,
    stale: &(dyn Fn() -> bool + Sync),
    read: impl FnOnce(ChildStdout),
) -> Option<()> {
    let mut child = (command.process_group(0))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let group = child.id();
    if let Some(output) = child.stdout.take() {
        let (done, over) = mpsc::channel::<()>();
        thread::scope(|scope| {
            scope.spawn(move || {
                while over.recv_timeout(WATCH) == Err(RecvTimeoutError::Timeout) {
                    if stale() {
                        let _ = crate::process::kill_group(group).map(|mut killer| killer.wait());
                        break;
                    }
                }
            });
            read(output);
            drop(done);
        });
    }
    crate::process::end(child);

    Some(())
}

/// Как часто чтение вывода `git grep` проверяет, не устарел ли поиск.
const WATCH: Duration = Duration::from_millis(50);

/// Строка вывода `git grep -n --column -z`: путь, номер строки, столбец в байтах и текст через
/// нулевые байты; `length` - длина искомого в символах.
fn parse(root: &Path, row: &[u8], length: usize) -> Option<Line> {
    let mut parts = row.splitn(4, |&byte| byte == 0);
    let path = parts.next()?;
    let name = String::from_utf8_lossy(path).into_owned();
    let number = |part: &[u8]| std::str::from_utf8(part).ok()?.parse::<usize>().ok();
    let line = number(parts.next()?)?.checked_sub(1)?;
    let byte = number(parts.next()?)?.checked_sub(1)?;
    let source = String::from_utf8_lossy(parts.next()?);
    let column = source.get(..byte).map_or(0, |head| head.chars().count());

    Some(found(
        root.join(OsStr::from_bytes(path)),
        name,
        line,
        &source,
        column,
        length,
    ))
}

/// Найденная строка: текст без отступа и место найденного в нём. От длинной строки остаётся
/// окно вокруг найденного: `AROUND` знаков с каждой стороны, обрезанный край - многоточием.
fn found(
    path: PathBuf,
    name: String,
    line: usize,
    source: &str,
    column: usize,
    length: usize,
) -> Line {
    let indent = source
        .chars()
        .take_while(|sign| sign.is_whitespace())
        .count();
    let text = source.trim();
    let start = column.saturating_sub(indent);
    let from = start.saturating_sub(AROUND);
    let to = start + length + AROUND;
    let mut window: String = text.chars().skip(from).take(to - from).collect();
    if text.chars().count() > to {
        window.push('…');
    }
    let (text, start) = match from {
        0 => (window, start),
        _ => (format!("…{window}"), start - from + 1),
    };

    Line {
        path,
        name,
        line,
        column,
        text,
        found: (start, start + length),
        colors: Vec::new(),
    }
}

/// Строки файла `file` проекта `root`, где есть искомое. Файл, который не читается, велик или
/// не похож на текст, пропускается.
fn look(root: &Path, file: &Path, query: &Query) -> Vec<Line> {
    let path = root.join(file);
    // Ссылка на устройство или канал читалась бы без конца.
    let small = fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() <= BIG);
    let Some(bytes) = small.then(|| fs::read(&path).ok()).flatten() else {
        return Vec::new();
    };
    if bytes.contains(&0) {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    let name = file.to_string_lossy().into_owned();
    let lines = text.split(['\n', '\r']).enumerate();
    let mut signs = Vec::new();

    lines
        .filter_map(|(line, source)| {
            let (start, end) = query.first(source, &mut signs)?;

            Some(found(
                path.clone(),
                name.clone(),
                line,
                source,
                start,
                end - start,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_line_is_tinted_without_its_added_opening_tag() {
        let mut lines = [found(
            PathBuf::from("a.php"),
            "a.php".into(),
            0,
            "$a = 1;",
            0,
            2,
        )];
        let mut enabled = [false; crate::syntax::Language::MODULES.len()];
        enabled[crate::syntax::Language::Php.module()] = true;
        tint(&mut lines, &enabled);
        let variable = crate::syntax::Class::of("variable").unwrap();
        assert!(
            lines[0].colors.contains(&(0, 2, variable)),
            "{:?}",
            lines[0].colors
        );
        let mut off = [found(PathBuf::from("a.php"), "a.php".into(), 0, "$a", 0, 2)];
        tint(&mut off, &[false; crate::syntax::Language::MODULES.len()]);
        assert!(off[0].colors.is_empty());
    }

    #[test]
    fn long_line_keeps_a_window_around_the_match() {
        let source = format!("  {}needle{}", "а".repeat(500), "б".repeat(500));
        let line = found(PathBuf::from("a"), "a".into(), 0, &source, 502, 6);
        let shown: Vec<char> = line.text.chars().collect();
        let (start, end) = line.found;
        assert_eq!(shown[start..end].iter().collect::<String>(), "needle");
        assert_eq!(shown.len(), 1 + AROUND + 6 + AROUND + 1);
        assert_eq!((shown[0], shown[shown.len() - 1]), ('…', '…'));
        let short = found(PathBuf::from("a"), "a".into(), 0, "  x needle", 4, 6);
        assert_eq!((short.text.as_str(), short.found), ("x needle", (2, 8)));
    }

    #[test]
    fn status_tells_what_the_search_found() {
        let mut grep = Grep::default();
        assert_eq!(grep.status(false), "");
        assert_eq!(grep.status(true), "нет совпадений");
        assert_eq!(grep.empty(true), "ничего не найдено");
        let line = |path: &str| Line {
            path: PathBuf::from(path),
            name: path.into(),
            line: 0,
            column: 0,
            text: String::new(),
            found: (0, 0),
            colors: Vec::new(),
        };
        grep.lines = vec![line("a"), line("a"), line("b")].into();
        assert_eq!(grep.status(true), "3 совпадения · 2 файла");
        grep.more = true;
        assert_eq!(grep.status(true), "3+ совпадения · 2 файла");
        grep.busy = true;
        assert_eq!(grep.status(true), "ищу…");
    }

    #[test]
    fn lines_of_one_file_go_under_its_row() {
        let paths = ["a", "a", "b", "a"].map(Path::new);
        assert_eq!(
            entries(paths.into_iter()),
            [
                Entry::File(0, 2),
                Entry::Hit(0),
                Entry::Hit(1),
                Entry::File(2, 1),
                Entry::Hit(2),
                Entry::File(3, 1),
                Entry::Hit(3),
            ]
        );
        assert_eq!(Grep::entry_of(&entries(paths.into_iter()), 2), 4);
    }

    #[test]
    fn stale_search_drops_its_work() {
        let root = std::env::temp_dir().join(format!("pepe-grep-stale-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let git = |arguments: &[&str]| {
            let done = Process::new("git")
                .arg("-C")
                .arg(&root)
                .args(arguments)
                .output()
                .unwrap();
            assert!(done.status.success(), "{arguments:?}");
        };
        git(&["init", "-q"]);
        // "noddle" равен "needle" по расстоянию и длине: подсказка - первый по алфавиту.
        std::fs::write(root.join("tracked.txt"), "a needle here\nnoddle\n").unwrap();
        git(&["add", "tracked.txt"]);
        std::fs::write(root.join("new.txt"), "another needle\n").unwrap();
        let (fresh, _) = search(&root, "needle", &|| false);
        assert_eq!(fresh.len(), 2);
        let (stale, _) = search(&root, "needle", &|| true);
        assert!(stale.is_empty());
        assert_eq!(guess(&root, "neddle", &|| false), Some("needle".into()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stale_search_ends_a_silent_program() {
        let started = Instant::now();
        let mut command = Process::new("sh");
        command.args(["-c", "sleep 30"]);
        let mut read = Vec::new();
        assert!(
            read_while_fresh(&mut command, &|| true, |mut output| {
                let _ = std::io::Read::read_to_end(&mut output, &mut read);
            })
            .is_some()
        );
        assert!(read.is_empty());
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn git_grep_row_gives_the_place_in_characters() {
        let row = "app/Валидация.php\x0051\x0015\x00    $код = MATCHES;".as_bytes();
        let line = parse(Path::new("/p"), row, 7).unwrap();
        assert_eq!(line.path, Path::new("/p/app/Валидация.php"));
        assert_eq!((line.line, line.column), (50, 11));
        assert_eq!(line.text, "$код = MATCHES;");
        assert_eq!(line.found, (7, 14));
    }

    #[test]
    fn project_files_are_walked_and_searched() {
        let root = std::env::temp_dir().join(format!("pepe-grep-{}", std::process::id()));
        fs::create_dir_all(root.join("src/deep")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::create_dir_all(root.join(".hidden")).unwrap();
        fs::write(
            root.join("src/a.rs"),
            "fn main() {}\r    let Needle = 1;\r\n",
        )
        .unwrap();
        fs::write(root.join("src/deep/b.rs"), "needle\n").unwrap();
        fs::write(root.join("src/bin.dat"), b"needle\0").unwrap();
        fs::write(root.join("target/c.rs"), "needle\n").unwrap();
        fs::write(root.join(".hidden/d.rs"), "needle\n").unwrap();
        let mut listed = Vec::new();
        super::super::prompt::walk(&root, Path::new(""), &mut listed, &|| false);
        listed.sort();
        let query = Query::new("needle");
        let hits: Vec<_> = listed
            .iter()
            .flat_map(|file| look(&root, file, &query))
            .collect();
        fs::remove_dir_all(&root).unwrap();

        let names = ["src/a.rs", "src/bin.dat", "src/deep/b.rs"];
        assert_eq!(listed, names.map(PathBuf::from));
        let found: Vec<_> = (hits.iter())
            .map(|hit| {
                (
                    hit.name.as_str(),
                    hit.line,
                    hit.column,
                    hit.text.as_str(),
                    hit.found,
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("src/a.rs", 1, 8, "let Needle = 1;", (4, 10)),
                ("src/deep/b.rs", 0, 0, "needle", (0, 6)),
            ]
        );
    }

    #[test]
    fn tracked_file_with_a_lone_carriage_return_gets_the_editor_line() {
        let root = std::env::temp_dir().join(format!("pepe-cr-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("mac.txt"), "a\rneedle\n").unwrap();
        fs::write(root.join("unix.txt"), "a\nb\nneedle\n").unwrap();
        let git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(args)
                .output()
                .unwrap()
                .status;
            assert!(status.success());
        };
        git(&["init", "-q"]);
        git(&["add", "mac.txt", "unix.txt"]);
        let found = tracked(&root, "needle", &Query::new("needle"), &|| false);
        fs::remove_dir_all(&root).unwrap();

        let places: Vec<_> = (found.iter())
            .map(|line| (line.name.as_str(), line.line))
            .collect();
        assert_eq!(places, [("mac.txt", 1), ("unix.txt", 2)]);
    }

    #[test]
    fn untracked_files_stop_being_read_once_enough_is_found() {
        let root = std::env::temp_dir().join(format!("pepe-look-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let files: Vec<PathBuf> = (0..100)
            .map(|n| PathBuf::from(format!("{n}.txt")))
            .collect();
        for file in &files {
            fs::write(root.join(file), "needle\n").unwrap();
        }
        let found = look_all(&root, &files, &Query::new("needle"), 5, &|| false);
        fs::remove_dir_all(&root).unwrap();
        let threads = thread::available_parallelism().map_or(1, |count| count.get());
        assert!(
            found.len() >= 5 && found.len() <= 5 * threads,
            "{}",
            found.len()
        );
        // Первые найденные - первые файлы по порядку, без пропусков.
        let first: Vec<&Path> = found[..5].iter().map(|line| line.path.as_path()).collect();
        let files: Vec<PathBuf> = files[..5].iter().map(|file| root.join(file)).collect();
        assert_eq!(
            first,
            files.iter().map(PathBuf::as_path).collect::<Vec<_>>()
        );
    }

    #[test]
    fn peek_shows_only_the_file_it_still_points_at() {
        let dir = std::env::temp_dir().join(format!("pepe-peek-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        fs::write(&a, "a\n").unwrap();
        fs::write(&b, "b\n").unwrap();
        let (mut app, _events) = crate::app::tests::headless();
        app.find.grep.lines = vec![
            found(a.clone(), "a.txt".into(), 0, "a", 0, 1),
            found(b.clone(), "b.txt".into(), 0, "b", 0, 1),
        ]
        .into();
        app.start_peek();
        app.peek_line();
        app.find.grep.picked = 1;
        app.peek_line();
        app.show(pepe_core::Buffer::open(&b).unwrap());
        app.show(pepe_core::Buffer::open(&a).unwrap());
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[app.active].buffer().path(), b);
        app.find.grep.picked = 0;
        app.peek_line();
        assert!(app.tabs.is_empty());
        app.end_peek(false);
        app.show(pepe_core::Buffer::open(&a).unwrap());
        assert!(app.tabs.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
