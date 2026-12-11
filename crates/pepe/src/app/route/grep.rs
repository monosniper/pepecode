//! Маршрутизация к поиску по проекту: поиск, предпросмотр, замена.

use crate::chrome::busy::msg::BusyMsg;
use crate::chrome::notice::msg::NoticeMsg;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Command, Cursor, Snapshot};
use pepe_ui::keys::Act;

use crate::{
    app::screen,
    app::{App, Event, SearchEvent},
    chrome::status::BackgroundWork,
    editor::{
        panes::msg::PanesMsg,
        texts::msg::ScrollAfter,
        texts::msg::{Aim, How, TextsMsg},
    },
    frame::derive,
    infra::answers,
    paint::{Target, Zone},
    search::{
        project_search::{
            Entry, ReplaceResult, SearchResults,
            flow::Typed,
            replace::replace_files,
            scan,
            scan::{guess, search},
        },
        prompt::msg::PromptKind,
    },
    text::{Phrase, Text, t},
    viewers::ViewKind,
};

impl App {
    /// Нажатие мыши при открытом окошке: строка списка выбирается (второе подряд открывает
    /// её), в предпросмотре ставится курсор, нажатие мимо окошка закрывает его. `true` - нажатие
    /// досталось окошку.
    pub(crate) fn grep_click(&mut self) -> bool {
        let entries = self.parts.search.grep().entries();
        let at = match self.parts.mouse.hovered_target() {
            Target::Line(row) => Some(Some(row)),
            _ if self.parts.mouse.zone() == Zone::Float => Some(None),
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
            _ if self.parts.mouse.hovered_target() == Target::Peek => return self.peek_click(),
            // В пустом списке стоит подсказка о близком имени: нажатие ищет его.
            Some(Some(_))
                if self.parts.search.grep().lines.is_empty()
                    && self.parts.search.grep().guess.is_some() =>
            {
                self.take_guess();
            }
            // Щелчок под коротким списком строку не выбирает.
            Some(Some(index)) if index >= self.parts.search.grep().lines.len() => {}
            Some(Some(index)) => {
                if self.parts.search.grep_press(index, Instant::now()) {
                    self.open_line(index, self.parts.mouse.modifiers().shift_key());
                } else {
                    let page = self.finder_page();
                    self.pick_line(index, page);
                }
            }
            // Нажатие в строку ввода возвращает ей клавиши.
            Some(None) => {
                self.parts.search.unfocus_peek();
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
        let Some(text) = self
            .parts
            .prompt
            .line()
            .filter(|prompt| prompt.ask == PromptKind::Grep)
            .map(|prompt| prompt.field.text.clone())
        else {
            return;
        };
        self.start_peek();
        match self.parts.search.grep_typed(text, Instant::now()) {
            Typed::Same => {
                self.peek_line();
                self.redraw();
            }
            Typed::Nothing | Typed::Soon => self.redraw(),
        }
    }

    /// Набор затих: поиск искомого `pending` уходит в фоновый поток.
    pub(crate) fn grep_due(&mut self) {
        let grepping = self.parts.prompt.grepping();
        let Some((query, (text, flags), id, searches, latest)) =
            self.parts.search.grep_job(grepping)
        else {
            return;
        };
        let (root, proxy) = (
            self.parts.files.tree().root().to_owned(),
            self.proxy.clone(),
        );
        let encodings: scan::Encodings = (self.parts.texts.iter())
            .map(|editor| (editor.buffer().path(), editor.buffer().encoding()))
            .filter(|(_, encoding)| *encoding != pepe_core::Encoding::UTF8)
            .map(|(path, encoding)| (path.to_owned(), encoding))
            .collect();
        let key = answers::Key::project(format!("grep {} {flags:?} {text}", root.display()));
        crate::infra::guard::spawn("поиск по проекту", move || {
            // Набрано новое искомое: этот поиск бросает работу на любом шаге.
            let stale = || !latest.is_current(id);
            let fetch = || {
                let (lines, more) = search(&root, &query, &encodings, &stale);
                // Не нашлось ничего - возможно, в искомом опечатка: ближайшее имя из проекта.
                let guess = (lines.is_empty() && !stale() && !query.flags().regex)
                    .then(|| guess(&root, &text, &stale))
                    .flatten();
                if stale() {
                    return None;
                }

                Some(SearchResults {
                    query: text.clone(),
                    flags,
                    lines: lines.into(),
                    more,
                    guess,
                })
            };
            searches.answer(key, fetch, |found| {
                // Ошибка отправки означает, что цикл событий уже завершён.
                let _ = proxy.send_event(Event::Search(SearchEvent::ProjectSearchDone(id, found)));
            });
        });
    }

    /// Ответ поиска номер `id`; устаревший отбрасывается. Обновлённый ответ на то же
    /// искомое оставляет выбранную строку на месте.
    pub(crate) fn search_done(&mut self, id: u64, found: SearchResults) {
        let Some(files) = self.parts.search.grep_done(id, found) else {
            return;
        };
        self.peek_line();
        self.redraw();
        // Поиск читает файлы с диска.
        self.color_pieces(files, false);
    }

    /// Клавиша списка в окошке: стрелки и страницы выбирают строку, Enter открывает её.
    /// `false` - клавиша не для списка, она правит текст поиска.
    pub(crate) fn grep_key(&mut self, act: Option<Act>, shift: bool, page: usize) -> bool {
        let (count, picked) = (
            self.parts.search.grep().lines.len(),
            self.parts.search.grep().picked,
        );
        if let Some(index) = crate::editor::keys::pick(act, picked, (count, page), false, |_| false)
        {
            self.pick_line(index, page);

            return true;
        }
        match act {
            Some(Act::ListAccept | Act::ListOpenAside | Act::FindSelectFound)
                if self.parts.search.grep().lines.is_empty()
                    && self.parts.search.grep().guess.is_some() =>
            {
                self.take_guess();

                true
            }
            Some(Act::ListAccept | Act::ListOpenAside | Act::FindSelectFound) => {
                self.open_line(self.parts.search.grep().picked, shift);

                true
            }
            _ => false,
        }
    }

    /// Выбирает строку `index` списка; список прокручивается, чтобы она была видна среди
    /// `page` видимых.
    pub(crate) fn pick_line(&mut self, index: usize, page: usize) {
        self.parts.search.pick_line(index, page);
        self.peek_line();
        self.redraw();
    }

    /// Ищет подсказанное близкое имя вместо набранного.
    pub(crate) fn take_guess(&mut self) {
        if let Some(guess) = self.parts.search.take_guess() {
            self.parts.prompt.set_text(guess);
            self.grep();
        }
    }

    /// Открывает найденную строку `index` и закрывает окошко; файл остаётся открытым, с `aside` -
    /// в соседней панели.
    pub(crate) fn open_line(&mut self, index: usize, aside: bool) {
        let Some(line) = self.parts.search.grep().lines.get(index) else {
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
        self.acted();
        let how = How::jump(self.records(), aside);
        let at = Some(Aim::center(place, false));
        self.send(TextsMsg::Open { path, at, how });
    }
}

impl App {
    /// Окошко открылось: запоминается показанная вкладка.
    pub(crate) fn start_peek(&mut self) {
        let from = self.parts.panes.shown().map(Path::to_owned);
        self.parts.search.start_peek(from);
    }

    /// Окошко закрывается, показывается вкладка, бывшая до него: переход к выбранному месту,
    /// если он есть, пойдёт уже от неё и попадёт в историю. `keep` - выбранный файл открыт
    /// насовсем: временная вкладка остаётся обычной. Иначе временная вкладка без правок
    /// закрывается.
    pub(crate) fn end_peek(&mut self, keep: bool) {
        let Some(peek) = self.parts.search.end_peek(keep) else {
            return;
        };
        if let Some(under) = peek.temporary.filter(|_| !keep) {
            self.send(TextsMsg::DropClean { under });
        }
        if let Some(path) = peek.from {
            self.send(PanesMsg::Put {
                path,
                aside: false,
                peek: false,
                show: true,
                record: false,
                settled: false,
            });
        }
    }

    /// Показывает в предпросмотре файл выбранной строки: открытый - его вкладкой, иначе
    /// временной вкладкой предпросмотра, прежняя временная без правок закрывается.
    pub(crate) fn peek_line(&mut self) {
        let Some((path, start, end)) = self.parts.search.picked_line() else {
            return;
        };
        let Some(stale) = self.parts.search.peek_at(&path, start, end) else {
            return;
        };
        if let Some(under) = stale {
            self.send(TextsMsg::DropClean { under });
        }
        match self.parts.panes.index_of(&path) {
            Some(_) => {
                self.send(PanesMsg::Put {
                    path,
                    aside: false,
                    peek: true,
                    show: true,
                    record: false,
                    settled: false,
                });
                self.place_peek();
            }
            None => {
                // Предпросмотр только читает файл: не переход, клавиши остаются у окошка.
                let how = How {
                    peek: true,
                    ..How::quiet()
                };
                self.send(TextsMsg::Open {
                    path: path.clone(),
                    at: None,
                    how,
                });
                self.parts.search.peek_load(path);
            }
        }
        self.redraw();
    }

    /// Ставит предпросмотр на найденное: оно выделено, строка - в трети области сверху.
    pub(crate) fn place_peek(&mut self) {
        let shown = self.parts.panes.shown().map(Path::to_owned);
        let Some((_, start, end)) = self.parts.search.take_peek_at(shown.as_deref()) else {
            return;
        };
        self.edit_shown(
            Command::Place {
                cursor: start,
                select: false,
            },
            ScrollAfter::Stay,
        );
        self.edit_shown(
            Command::Place {
                cursor: end,
                select: true,
            },
            ScrollAfter::Stay,
        );
        let rows = self.peek_rows() as f64;
        if let Some(editor) = self.parts.texts.shown() {
            let row = editor.row_at(start) as f64;
            let (top, left) = (editor.top(), editor.left());
            let scroll = Command::Scroll(row - (rows / 3.0).floor() - top);
            for command in [scroll, Command::Shift(-left)] {
                let run = |texts: &mut crate::editor::Texts, fx: &mut _| {
                    texts.run(None, command, ScrollAfter::Stay, None, fx);
                };
                self.within(|parts| &mut parts.texts, run);
            }
        }
        self.redraw();
    }

    /// Стоит ли указатель над предпросмотром.
    pub(crate) fn over_peek(&self) -> bool {
        self.parts.prompt.grepping() && self.parts.mouse.hovered_target() == Target::Peek
    }

    /// Сколько строк видно в предпросмотре и ширина его области, пока окошко открыто.
    pub(crate) fn peek_view(&mut self) -> Option<(usize, usize)> {
        if !self.parts.prompt.grepping() {
            return None;
        }
        let (area, scale) = derive::sheet(
            &self.parts,
            screen(&self.surface),
            self.parts.panes.active(),
        )?;
        let crate::paint::Area { width, height, .. } = self.painter.peek_area(scale, area)?;

        Some(((height / crate::paint::line_height(scale)).max(1), width))
    }

    /// Сколько строк текста видно в предпросмотре.
    pub(crate) fn peek_rows(&mut self) -> usize {
        let Some((area, scale)) = derive::sheet(
            &self.parts,
            screen(&self.surface),
            self.parts.panes.active(),
        ) else {
            return 1;
        };

        let line = crate::paint::line_height(scale);

        (self.painter.peek_area(scale, area)).map_or(1, |peek| (peek.height / line).max(1))
    }

    /// Сколько строк списка видно в окошке.
    pub(crate) fn finder_page(&mut self) -> usize {
        let Some((area, scale)) = derive::sheet(
            &self.parts,
            screen(&self.surface),
            self.parts.panes.active(),
        ) else {
            return 1;
        };

        let modal = self.parts.prompt.listing_modal();
        let count = self.parts.prompt.hits().len();

        self.painter.finder_page(scale, area, (modal, count))
    }

    /// Место в тексте предпросмотра под указателем (граница символов) и символ под ним.
    pub(crate) fn peek_spot(&mut self) -> (Option<Cursor>, Option<Cursor>) {
        let mut found = || {
            let scale = derive::sheet(
                &self.parts,
                screen(&self.surface),
                self.parts.panes.active(),
            )?
            .1;
            let peek = self.painter.hits().find(Target::Peek)?.rect;
            let editor = self.parts.texts.shown()?;
            let (x, y) = (
                self.parts.mouse.window().x - f64::from(peek.left),
                self.parts.mouse.window().y - f64::from(peek.top),
            );

            Some(self.painter.peek_locate((x, y), peek.height, scale, editor))
        };

        found().unwrap_or((None, None))
    }

    /// Нажатие в предпросмотре - как в редакторе: курсор встаёт под указатель (с Shift -
    /// выделение до него) и начинается протяжка; второе нажатие подряд в то же место выделяет
    /// слово, третье - строку. Клавиши переходят к предпросмотру.
    pub(crate) fn peek_click(&mut self) -> bool {
        let (Some(cursor), letter) = self.peek_spot() else {
            return true;
        };
        let now = Instant::now();
        let Some(clicks) = self.parts.search.peek_press(cursor, now) else {
            return true;
        };
        let dragging = self.click_text(cursor, letter, clicks);
        self.parts.search.peek_dragging(dragging);
        self.redraw();

        true
    }

    /// Указатель двинулся при зажатой кнопке в предпросмотре: выделение тянется за ним.
    pub(crate) fn peek_drag(&mut self) {
        if !self.parts.search.peek_dragged() {
            return;
        }
        if let (Some(cursor), _) = self.peek_spot() {
            self.edit_shown(
                Command::Place {
                    cursor,
                    select: true,
                },
                ScrollAfter::Stay,
            );
        }
    }
}

impl App {
    /// Флажок замены у строки списка `row`: файл этой строки отмечается или снимается.
    pub(crate) fn check_file(&mut self, row: usize) {
        if !self.parts.search.check_file(row) {
            return;
        }
        self.redraw();
    }

    /// Заменяет искомое шаблоном замены во всех файлах проекта, кроме снятых флажком: в фоне,
    /// итог приходит событием `Replaced`.
    pub(crate) fn replace_project(&mut self) {
        let with = self.parts.prompt.line().and_then(|prompt| prompt.with());
        let (Some((query, skipped)), Some(with)) = (self.parts.search.replace_job(), with) else {
            return;
        };
        let with = with.to_owned();
        let root = self.parts.files.tree().root().to_owned();
        let open: HashMap<PathBuf, Snapshot> = (self.parts.texts.iter())
            .map(|editor| editor.buffer())
            .filter(|buffer| buffer.is_supported() && ViewKind::of(buffer.path()).edits_text())
            .map(|buffer| (buffer.path().to_owned(), buffer.snapshot()))
            .collect();
        let proxy = self.proxy.clone();
        let by = crate::app::ask::by(crate::app::Part::Search);
        self.send(BusyMsg::Begin {
            work: BackgroundWork::Replacing,
            by,
        });
        crate::infra::guard::spawn("замена по проекту", move || {
            let files = scan::project_files(&root, &|| false);
            let replaced = replace_files(&root, &files, (&query, &with), (&open, &skipped));
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Search(SearchEvent::Replaced(replaced)));
        });
    }

    /// Итог замены по проекту: правки открытых вкладок применяются, если их текст с тех пор
    /// не менялся; список поиска ищется заново, итог - в строке статуса.
    pub(crate) fn replaced(&mut self, replaced: ReplaceResult) {
        let ReplaceResult {
            tabs,
            written,
            mut failed,
        } = replaced;
        let (mut count, mut files) = (written.iter().sum::<usize>(), written.len());
        for (path, revision, swaps) in tabs {
            let index = (self.parts.panes.index_of(&path)).filter(|&index| {
                self.parts.texts[&self.parts.panes[index]]
                    .buffer()
                    .revision()
                    == revision
            });
            let Some(index) = index else {
                let name = crate::infra::util::relative(&path, self.parts.files.tree().root());
                failed.push(format!("{}: {}", name.display(), t(Text::ChangedMeanwhile)));
                continue;
            };
            let swapped = swaps.len();
            if self
                .parts
                .texts
                .apply(self.parts.panes.get(index), Command::Replace(swaps))
            {
                let path = [path];
                self.within(
                    |parts| &mut parts.texts,
                    |texts, fx| texts.announce(&path, fx),
                );
                (count, files) = (count + swapped, files + 1);
            }
        }
        self.parts.search.mark_stale();
        self.grep();
        let done = Phrase::Replaced { count, files }.to_string();
        if failed.is_empty() {
            return self.send(NoticeMsg::Done(done));
        }
        let failed = failed.join(", ");
        self.send(NoticeMsg::Fail(
            Phrase::NotReplaced {
                done: &done,
                failed: &failed,
            }
            .to_string(),
        ));
    }
}
