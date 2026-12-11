//! Поиск по проекту в окошке посреди экрана: ищет по мере набора, найденные строки - списком,
//! под ним - предпросмотр. Предпросмотр - настоящий редактор файла выбранной строки: файл,
//! не открытый во вкладке, открывается временной вкладкой предпросмотра, как в IDEA. Она
//! закрывается вместе с окошком, если в ней ничего не правили, и остаётся обычной вкладкой,
//! если правили или файл открыт двойным нажатием.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::{Flags, Query};

use crate::editor::pointer::Clicks;
use crate::text::{Phrase, Text, t};

pub(crate) mod flow;
pub(crate) mod peek;
pub(crate) mod replace;
pub(crate) mod scan;

use crate::lang::syntax::{Colors, pieces::Spot};
pub(crate) use peek::PreviewTab;
pub use replace::ReplaceResult;

/// Наибольшее число найденных строк в списке.
const LINES: usize = 1000;
/// Пауза после набранной буквы: поиск начинается, когда набор затих.
pub(crate) const TYPING_PAUSE: Duration = Duration::from_millis(120);
/// Сколько знаков строки вокруг найденного остаётся в списке.
const AROUND: usize = 200;
/// Файл крупнее этого не просматривается.
pub(crate) const BIG: u64 = 2 << 20;

/// Найденная строка.
#[derive(Debug, Clone, PartialEq)]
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
    /// Где `text` лежит в строке файла: по нему режутся цвета разбора файла.
    pub(crate) spot: Spot,
}

/// Найденное поиском: искомое с переключателями, строки, было ли их больше и близкое имя из
/// проекта, если не нашлось ничего.
#[derive(Clone, PartialEq)]
pub struct SearchResults {
    pub(crate) query: String,
    pub(crate) flags: Flags,
    pub(crate) lines: Arc<[Line]>,
    pub(crate) more: bool,
    pub(crate) guess: Option<String>,
}

/// Состояние окошка поиска по проекту.
#[derive(Debug, Default)]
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
    /// Найденное прошлыми поисками (общий кэш ответов): сбрасывается изменениями на диске.
    searches: crate::infra::answers::Shared<SearchResults>,
    /// Нажатия на строку списка: второе на ту же строку подряд открывает её.
    clicks: Clicks<usize>,
    /// Номер последнего запроса: поток с другим номером свой ответ не присылает.
    latest: crate::infra::work_queue::Latest,
    /// Срок, когда затих набор и поиск искомого `pending` начинается.
    pub(crate) due: Option<Instant>,
    /// Предпросмотр, пока окошко открыто.
    pub(crate) peek: Option<PreviewTab>,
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
                    path: &line.path,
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

    /// Цвета строк файла `path` готовы: его найденные строки перекрашиваются. `true` - такие
    /// строки есть.
    pub(super) fn recolor(&mut self, path: &Path, colors: &Colors) -> bool {
        if !self.lines.iter().any(|line| line.path == path) {
            return false;
        }
        let mut lines = self.lines.to_vec();
        for line in lines.iter_mut().filter(|line| line.path == path) {
            line.colors =
                (colors.get(line.line)).map_or_else(Vec::new, |spans| line.spot.cut(spans));
        }
        self.lines = lines.into();

        true
    }

    /// Файлы на диске изменились: найденное могло устареть.
    pub(crate) fn mark_stale(&mut self) {
        self.searches.lock().clear();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::Event;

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
            spot: Spot::default(),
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
    fn fresh_answer_to_the_same_search_replaces_the_list_and_keeps_the_pick() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        let line = |number: usize| Line {
            path: PathBuf::from("/p/a.txt"),
            name: "a.txt".into(),
            line: number,
            column: 0,
            text: String::new(),
            found: (0, 0),
            colors: Vec::new(),
            spot: Spot::default(),
        };
        let found = |numbers: &[usize]| SearchResults {
            query: "a".into(),
            flags: Flags::default(),
            lines: numbers.iter().map(|&number| line(number)).collect(),
            more: false,
            guess: None,
        };
        let id = app.parts.search.grep.latest.current();
        app.parts.search.grep.busy = true;
        app.search_done(id, found(&[1, 2]));
        app.parts.search.grep.picked = 1;
        app.search_done(id, found(&[1, 2, 3]));
        assert_eq!(app.parts.search.grep.lines.len(), 3);
        assert_eq!(app.parts.search.grep.picked, 1);
        // Другое искомое - список сначала.
        app.parts.search.grep.busy = true;
        app.search_done(
            id,
            SearchResults {
                query: "b".into(),
                ..found(&[5])
            },
        );
        assert_eq!(app.parts.search.grep.picked, 0);
    }

    /// Ждёт событие цветов файла без вкладки и отдаёт его окну.
    fn file_colored(app: &mut App, events: &std::sync::mpsc::Receiver<Event>) {
        let wait = Duration::from_secs(10);
        while let Ok(event) = events.recv_timeout(wait) {
            if let Event::Lang(event @ crate::app::LangEvent::FileColored(..)) = event {
                return app.on_lang(event);
            }
        }
        panic!("нет цветов файла");
    }

    #[test]
    fn found_lines_take_colors_of_a_clean_tab_at_once_and_of_the_file_on_disk_otherwise() {
        use crate::app::LangEvent;
        let dir = crate::infra::util::TempDir::new("grep-colors");
        let (open, closed) = (dir.join("open.php"), dir.join("closed.rs"));
        std::fs::write(&open, "<?php\n/*\n * $a\n */\n").unwrap();
        std::fs::write(&closed, "fn f() {\n    let s = \"a\n    b\";\n}\n").unwrap();
        let (mut app, events) = crate::app::tests::headless();
        let buffer = pepe_core::Buffer::open(&open).unwrap();
        crate::app::tests::add_tab(&mut app, pepe_core::Editor::new(buffer));
        app.text_changed(0);
        while let Ok(event) = events.recv_timeout(Duration::from_secs(10)) {
            if let Event::Lang(event @ LangEvent::Highlighted(..)) = event {
                app.on_lang(event);
                break;
            }
        }
        let found = |app: &mut App| {
            let lines = vec![
                scan::found(open.clone(), "open.php".into(), 2, " * $a", 3, 2),
                scan::found(closed.clone(), "closed.rs".into(), 2, "    b\";", 4, 1),
            ];
            let id = app.parts.search.grep.latest.current();
            app.parts.search.grep.busy = true;
            app.search_done(
                id,
                SearchResults {
                    query: "a".into(),
                    flags: Flags::default(),
                    lines: lines.into(),
                    more: false,
                    guess: None,
                },
            );
        };
        let base = |line: &Line| -> Vec<(String, crate::lang::syntax::Class)> {
            (line.colors.iter())
                .map(|&(start, end, class)| {
                    let base = crate::lang::syntax::Class(pepe_ui::syntax::SCOPES[class.index()].1);
                    (line.text[start as usize..end as usize].to_owned(), base)
                })
                .collect()
        };
        let class = |name| crate::lang::syntax::Class::of(name).unwrap();
        let (comment, string) = (class("comment"), class("string"));
        found(&mut app);
        assert_eq!(
            base(&app.parts.search.grep.lines[0]),
            [("* $a".to_owned(), comment)]
        );
        assert!(app.parts.search.grep.lines[1].colors.is_empty());
        file_colored(&mut app, &events);
        assert_eq!(
            base(&app.parts.search.grep.lines[1])[0],
            ("b\"".to_owned(), string)
        );
        // Строка над комментарием во вкладке: её строки разошлись с диском, где искал поиск.
        crate::app::tests::tab_mut(&mut app, 0)
            .apply(pepe_core::Command::Insert("$b = 1;\n".into()));
        app.text_changed(0);
        found(&mut app);
        assert!(app.parts.search.grep.lines[0].colors.is_empty());
        while app.parts.search.grep.lines[0].colors.is_empty() {
            file_colored(&mut app, &events);
        }
        assert_eq!(
            base(&app.parts.search.grep.lines[0]),
            [("* $a".to_owned(), comment)]
        );
    }
}
