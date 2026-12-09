//! Поиск по проекту в окошке посреди экрана: ищет по мере набора, найденные строки - списком,
//! под ним - предпросмотр. Предпросмотр - настоящий редактор файла выбранной строки: файл,
//! не открытый во вкладке, открывается временной вкладкой предпросмотра, как в IDEA. Она
//! закрывается вместе с окошком, если в ней ничего не правили, и остаётся обычной вкладкой,
//! если правили или файл открыт двойным нажатием.

use crate::app::SearchEvent;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::{Cursor, Flags, Query};
use winit::keyboard::{Key, NamedKey};

use crate::paint::{Target, Zone};
use crate::text::{Phrase, Text, t};
use crate::{
    app::{App, Event},
    editor::pointer::Clicks,
    search::prompt::Ask,
};

mod peek;
mod replace;
mod scan;

pub(crate) use peek::Peek;
pub use replace::Replaced;
use scan::{guess, search, tint};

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
    pub(crate) path: PathBuf,
    /// Путь от корня проекта.
    pub(crate) name: String,
    pub(crate) line: usize,
    /// Столбец начала найденного в строке файла, в символах.
    pub(crate) column: usize,
    /// Строка без отступа и где в ней найденное: начало и конец в символах.
    pub(crate) text: String,
    pub(crate) found: (usize, usize),
    /// Цвета подсветки синтаксиса строки: участки в байтах от начала `text`.
    pub(crate) colors: Vec<crate::lang::syntax::Span>,
}

/// Найденное прошлым поиском: искомое с переключателями, строки, было ли их больше и близкое
/// имя из проекта, если не нашлось ничего.
#[derive(Clone)]
struct Searched {
    query: String,
    flags: Flags,
    lines: Arc<[Line]>,
    more: bool,
    guess: Option<String>,
}

/// Состояние окошка поиска по проекту.
#[derive(Default)]
pub(crate) struct Grep {
    pub(crate) lines: Arc<[Line]>,
    /// Выбранная строка.
    pub(crate) picked: usize,
    pub(crate) scroll: crate::editor::scroll::List,
    /// Найдено больше, чем показано.
    pub(crate) more: bool,
    /// Поиск идёт.
    pub(crate) busy: bool,
    /// Искомое и переключатели, к которым относится список, и искомое поиска в работе.
    pub(crate) query: String,
    flags: Flags,
    pending: (String, Flags),
    /// Искомое набранного: по нему - замена в строках списка.
    matcher: Option<Arc<Query>>,
    /// Файлы, с которых при замене снят флажок: их замена не трогает.
    skipped: HashSet<PathBuf>,
    /// Список мог устареть: диск менялся после поиска.
    stale: bool,
    /// Найденное прошлыми поисками: искомое, строки и было ли их больше; последний - в конце.
    searches: Vec<Searched>,
    /// Нажатия на строку списка: второе на ту же строку подряд открывает её.
    clicks: Clicks<usize>,
    /// Номер последнего запроса: поток с другим номером свой ответ не присылает.
    latest: crate::infra::work_queue::Latest,
    /// Срок, когда затих набор и поиск искомого `pending` начинается.
    pub(crate) due: Option<Instant>,
    /// Предпросмотр, пока окошко открыто.
    pub(crate) peek: Option<Peek>,
    /// Файлы, открытые предпросмотром и ещё читающиеся: вкладкой встанет только тот, что к
    /// приходу ещё показан предпросмотром.
    pub(crate) loading: HashSet<PathBuf>,
    /// Ничего не нашлось, а в проекте есть близкое имя: возможно, искали его.
    pub(crate) guess: Option<String>,
}

/// Строка списка окошка: файл (номер его первой найденной строки и сколько их) или
/// найденная строка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Entry {
    File(usize, usize),
    Hit(usize),
}

/// Строки списка по найденным строкам в файлах `paths` (по порядку, строки одного файла
/// подряд): перед строками каждого файла - строка файла.
pub(crate) fn entries<'a>(paths: impl Iterator<Item = &'a Path>) -> Vec<Entry> {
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
    pub(crate) fn entries(&self) -> Vec<Entry> {
        entries(self.lines.iter().map(|line| line.path.as_path()))
    }

    /// Строка `entry` окошка: файл с числом найденного (при замене шаблоном `with` - с
    /// флажком) или найденная строка с подсветкой (при замене - с заменой на месте найденного).
    pub(crate) fn row(&self, entry: Entry, with: Option<&str>) -> crate::paint::GrepRow<'_> {
        match entry {
            Entry::File(first, count) => {
                let line = &self.lines[first];
                let name = &line.name;
                let (dir, file) = name.rsplit_once('/').unwrap_or(("", name));

                crate::paint::GrepRow::File {
                    name: file,
                    dir,
                    count,
                    checked: with.map(|_| self.checked(&line.path)),
                }
            }
            Entry::Hit(index) => self.hit_row(&self.lines[index], with),
        }
    }

    /// Номер строки списка с найденной строкой `index`.
    pub(crate) fn entry_of(entries: &[Entry], index: usize) -> usize {
        (entries.iter())
            .position(|&entry| entry == Entry::Hit(index))
            .unwrap_or(0)
    }

    /// Сводка в поле запроса; `typed` - набрано ли что-то.
    pub(crate) fn status(&self, typed: bool) -> String {
        let files = self.entries().len() - self.lines.len();
        match (self.busy, self.lines.len()) {
            (true, _) => t(Text::Searching).to_owned(),
            (_, 0) if !typed => String::new(),
            (_, 0) => t(Text::NoMatches).to_owned(),
            (_, matches) => Phrase::MatchesInFiles {
                matches,
                more: self.more,
                files,
            }
            .to_string(),
        }
    }

    /// Надпись на месте пустого списка; `typed` - набрано ли что-то.
    pub(crate) fn empty(&self, typed: bool) -> &'static str {
        match (self.busy, typed) {
            (true, _) => t(Text::Searching),
            (_, false) => t(Text::WhatToSearch),
            (_, true) => t(Text::NothingFound),
        }
    }

    /// Файлы на диске изменились: найденное могло устареть.
    pub(crate) fn mark_stale(&mut self) {
        self.searches.clear();
        // Показанный список остаётся, но то же искомое при следующем открытии ищется заново.
        self.stale = true;
    }

    /// Проект сменился: найденное и прошлые поиски забываются, поиск в работе отменяется.
    pub(crate) fn clear(&mut self) {
        self.reset();
        let (latest, peek) = (self.latest.clone(), self.peek.take());
        *self = Self {
            latest,
            peek,
            ..Self::default()
        };
    }

    /// Поиск в работе отменяется, а найденное и выбранная строка остаются - окошко, открытое
    /// снова без выделения, показывает их же.
    pub(crate) fn reset(&mut self) {
        self.latest.next();
        self.busy = false;
    }
}

impl App {
    /// Нажатие мыши при открытом окошке: строка списка выбирается (второе подряд открывает
    /// её), в предпросмотре ставится курсор, нажатие мимо окошка закрывает его. `true` - нажатие
    /// досталось окошку.
    pub(crate) fn grep_click(&mut self) -> bool {
        let entries = self.find.grep.entries();
        let at = match self.mouse.hot() {
            Target::Line(row) => Some(Some(row)),
            _ if self.mouse.zone() == Zone::Float => Some(None),
            _ => None,
        };
        // Строка файла выбирает его первую найденную строку.
        let at = at.map(|row| {
            row.map(|row| match entries.get(row) {
                Some(Entry::File(first, _) | Entry::Hit(first)) => *first,
                None => usize::MAX,
            })
        });
        match at {
            _ if self.mouse.hot() == Target::Peek => return self.peek_click(),
            // В пустом списке стоит подсказка о близком имени: нажатие ищет его.
            Some(Some(_)) if self.find.grep.lines.is_empty() && self.find.grep.guess.is_some() => {
                self.take_guess();
            }
            // Щелчок под коротким списком строку не выбирает.
            Some(Some(index)) if index >= self.find.grep.lines.len() => {}
            Some(Some(index)) => {
                if self.find.grep.clicks.press(Instant::now(), index) > 1 {
                    self.find.grep.clicks.reset();
                    self.open_line(index, self.mouse.modifiers().shift_key());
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

    /// Текст окошка или переключатели изменились: после паузы набора ищется заново.
    pub(crate) fn grep(&mut self) {
        let Some(text) = (self.find.prompt.as_ref())
            .filter(|prompt| prompt.ask == Ask::Grep)
            .map(|prompt| prompt.field.text.clone())
        else {
            return;
        };
        self.start_peek();
        self.find.grep.due = None;
        let flags = self.find.flags;
        self.find.grep.matcher = self.query().map(Arc::new);
        let grep = &mut self.find.grep;
        // Окошко открыто снова с прежним искомым: список уже есть, выбранная строка на месте.
        if (&text, flags) == (&grep.query, grep.flags) && !grep.busy && !grep.stale {
            self.peek_line();
            return self.redraw();
        }
        grep.guess = None;
        grep.skipped.clear();
        let cached = |found: &Searched| (&found.query, found.flags) == (&text, flags);
        // Это уже искали, и диск с тех пор не менялся: список берётся из кэша.
        if let Some(at) = grep.searches.iter().position(cached) {
            grep.latest.next();
            // Взятый из кэша поиск - снова последний: вытесняется давно не нужный.
            let searched = grep.searches.remove(at);
            grep.searches.push(searched.clone());
            let Searched {
                query,
                flags,
                lines,
                more,
                guess,
            } = searched;
            (grep.lines, grep.more, grep.busy) = (lines, more, false);
            grep.guess = guess;
            grep.picked = 0;
            grep.scroll.reset();
            (grep.query, grep.flags, grep.stale) = (query, flags, false);
            self.peek_line();
            return self.redraw();
        }
        grep.latest.next();
        // Пусто или ошибка в выражении: искать нечего.
        if grep.matcher.is_none() {
            (grep.lines, grep.more, grep.busy) = (Arc::default(), false, false);
            grep.query.clear();
            return self.redraw();
        }
        // Список прежнего искомого к новому не относится: он убирается сразу.
        (grep.lines, grep.more, grep.picked) = (Arc::default(), false, 0);
        grep.scroll.reset();
        grep.busy = true;
        grep.pending = (text, flags);
        grep.due = Some(Instant::now() + SETTLE);
        self.redraw();
    }

    /// Набор затих: поиск искомого `pending` уходит в фоновый поток.
    pub(crate) fn grep_due(&mut self) {
        let Some(query) = self
            .find
            .grep
            .matcher
            .clone()
            .filter(|_| self.find.grepping())
        else {
            return;
        };
        let (text, id) = (
            self.find.grep.pending.0.clone(),
            self.find.grep.latest.current(),
        );
        let (root, proxy, latest) = (
            self.files.tree().root().to_owned(),
            self.proxy.clone(),
            self.find.grep.latest.clone(),
        );
        let enabled = self.chrome.settings().languages;
        let encodings: scan::Encodings = (self.tabs.iter())
            .map(|editor| (editor.buffer().path(), editor.buffer().encoding()))
            .filter(|(_, encoding)| *encoding != pepe_core::Encoding::UTF8)
            .map(|(path, encoding)| (path.to_owned(), encoding))
            .collect();
        crate::infra::guard::spawn("поиск по проекту", move || {
            // Набрано новое искомое: этот поиск бросает работу на любом шаге.
            let stale = || !latest.is_current(id);
            let (mut lines, more) = search(&root, &query, &encodings, &stale);
            // Не нашлось ничего - возможно, в искомом опечатка: ближайшее имя из проекта.
            let guess = (lines.is_empty() && !stale() && !query.flags().regex)
                .then(|| guess(&root, &text, &stale))
                .flatten();
            if stale() {
                return;
            }
            tint(&mut lines, &enabled);
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Search(SearchEvent::Grepped(id, lines, more, guess)));
        });
    }

    /// Ответ поиска номер `id`; устаревший отбрасывается.
    pub(crate) fn grepped(&mut self, id: u64, lines: Vec<Line>, more: bool, guess: Option<String>) {
        if !self.find.grep.latest.is_current(id) {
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
        (self.find.grep.query, self.find.grep.flags) = std::mem::take(&mut self.find.grep.pending);
        self.find.grep.stale = false;
        let searches = &mut self.find.grep.searches;
        if searches.len() >= SEARCHES {
            searches.remove(0);
        }
        searches.push(Searched {
            query: self.find.grep.query.clone(),
            flags: self.find.grep.flags,
            lines,
            more,
            guess,
        });
        self.peek_line();
        self.redraw();
    }

    /// Клавиша списка в окошке: стрелки и страницы выбирают строку, Enter открывает её.
    /// `false` - клавиша не для списка, она правит текст поиска.
    pub(crate) fn grep_key(&mut self, key: &Key, page: usize) -> bool {
        let (count, picked) = (self.find.grep.lines.len(), self.find.grep.picked);
        if let Some(index) = crate::editor::keys::pick(key, picked, (count, page), false, |_| false)
        {
            self.pick_line(index, page);

            return true;
        }
        match key {
            Key::Named(NamedKey::Enter)
                if self.find.grep.lines.is_empty() && self.find.grep.guess.is_some() =>
            {
                self.take_guess();

                true
            }
            Key::Named(NamedKey::Enter) => {
                self.open_line(self.find.grep.picked, self.mouse.modifiers().shift_key());

                true
            }
            _ => false,
        }
    }

    /// Выбирает строку `index` списка; список прокручивается, чтобы она была видна среди
    /// `page` видимых.
    pub(crate) fn pick_line(&mut self, index: usize, page: usize) {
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
    pub(crate) fn open_line(&mut self, index: usize, aside: bool) {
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
        self.leave_grep(path, place, aside);
    }

    /// Окошко поиска закрывается, файл `path` открывается насовсем с курсором на `place`;
    /// `aside` - в соседней панели.
    pub(crate) fn leave_grep(&mut self, path: PathBuf, place: Cursor, aside: bool) {
        self.end_peek(true);
        self.dismiss();
        match aside {
            true => self.go_aside(path, Some(place), false),
            false => self.go(path, Some(place)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
