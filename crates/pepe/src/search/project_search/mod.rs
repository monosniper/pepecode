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

pub(crate) mod flow;
pub(crate) mod peek;
pub(crate) mod replace;

use crate::lang::syntax::Colors;
use crate::search::msg::SearchResults;
pub(crate) use peek::PreviewTab;
use pepe_lib::search::project_search::{
    Line,
    rows::{self, Entry, entries},
};

/// Пауза после набранной буквы: поиск начинается, когда набор затих.
pub(crate) const TYPING_PAUSE: Duration = Duration::from_millis(120);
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
    /// Срок следующего шага доезда прокрутки списка: список едет, кадр нужен.
    pub(crate) glide: Option<Instant>,
    /// Предпросмотр, пока окошко открыто.
    pub(crate) peek: Option<PreviewTab>,
    /// Ничего не нашлось, а в проекте есть близкое имя: возможно, искали его.
    pub(crate) guess: Option<String>,
    /// Набранное в окошке: искомое и замена (`None` - поле замены закрыто).
    pub(crate) typed: (String, Option<String>),
}

impl Grep {
    /// Строки списка окошка.
    pub(crate) fn entries(&self) -> Vec<Entry> {
        entries(self.lines.iter().map(|line| line.path.as_path()))
    }

    /// Строка `entry` окошка; `with` - шаблон замены.
    pub(crate) fn row(&self, entry: Entry, with: Option<&str>) -> crate::paint::GrepRow<'_> {
        let swap = with.map(|with| (self.matcher.as_deref(), with));

        rows::row(&self.lines, entry, swap, |path| {
            !self.skipped.contains(path)
        })
    }

    /// Сводка в поле запроса; `typed` - набрано ли что-то.
    pub(crate) fn status(&self, typed: bool) -> String {
        rows::status((self.busy, typed), &self.lines, self.more)
    }

    /// Надпись на месте пустого списка; `typed` - набрано ли что-то.
    pub(crate) fn empty(&self, typed: bool) -> &'static str {
        rows::empty(self.busy, typed)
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
    use crate::app::{App, Event, Msg};
    use crate::lang::parse::msg::ParseMsg;
    use crate::lang::syntax::pieces::Spot;
    use crate::search::msg::SearchMsg;
    use pepe_lib::search::project_search::scan;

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
        let id = crate::app::tests::search(&app).grep().latest.current();
        app.send(SearchMsg::GrepDone {
            id,
            found: found(&[1, 2]),
        });
        app.send(SearchMsg::Line(pepe_ui::keys::Act::ListDown));
        app.send(SearchMsg::GrepDone {
            id,
            found: found(&[1, 2, 3]),
        });
        let grep = crate::app::tests::search(&app).grep();
        assert_eq!((grep.lines.len(), grep.picked), (3, 1));
        // Другое искомое - список сначала.
        let found = SearchResults {
            query: "b".into(),
            ..found(&[5])
        };
        app.send(SearchMsg::GrepDone { id, found });
        assert_eq!(crate::app::tests::search(&app).grep().picked, 0);
    }

    /// Ждёт ответ потока цветов файла с диска и отдаёт его `Parse`.
    fn file_colored(app: &mut App, events: &std::sync::mpsc::Receiver<Event>) {
        let wait = Duration::from_secs(10);
        while let Ok(event) = events.recv_timeout(wait) {
            if let Event::Reply(msg @ Msg::Parse(ParseMsg::FileColored(..))) = event {
                return app.send(msg);
            }
        }
        panic!("нет цветов файла");
    }

    #[test]
    fn found_lines_take_colors_of_a_clean_tab_at_once_and_of_the_file_on_disk_otherwise() {
        let dir = crate::infra::util::TempDir::new("grep-colors");
        let (open, closed) = (dir.join("open.php"), dir.join("closed.rs"));
        std::fs::write(&open, "<?php\n/*\n * $a\n */\n").unwrap();
        std::fs::write(&closed, "fn f() {\n    let s = \"a\n    b\";\n}\n").unwrap();
        let (mut app, events) = crate::app::tests::headless();
        let buffer = pepe_core::Buffer::open(&open).unwrap();
        crate::app::tests::add_tab(&mut app, pepe_core::Editor::new(buffer));
        crate::app::tests::opened(&mut app, 0);
        crate::app::tests::highlighted(&mut app, &events);
        let found = |app: &mut App| {
            let lines = vec![
                scan::found(open.clone(), "open.php".into(), 2, " * $a", 3, 2),
                scan::found(closed.clone(), "closed.rs".into(), 2, "    b\";", 4, 1),
            ];
            let id = crate::app::tests::search(app).grep().latest.current();
            let found = SearchResults {
                query: "a".into(),
                flags: Flags::default(),
                lines: lines.into(),
                more: false,
                guess: None,
            };
            app.send(SearchMsg::GrepDone { id, found });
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
        let line =
            |app: &App, index: usize| crate::app::tests::search(app).grep().lines[index].clone();
        found(&mut app);
        assert_eq!(base(&line(&app, 0)), [("* $a".to_owned(), comment)]);
        assert!(line(&app, 1).colors.is_empty());
        file_colored(&mut app, &events);
        assert_eq!(base(&line(&app, 1))[0], ("b\"".to_owned(), string));
        // Строка над комментарием во вкладке: её строки разошлись с диском, где искал поиск.
        crate::app::tests::tab_mut(&mut app, 0)
            .apply(pepe_core::Command::Insert("$b = 1;\n".into()));
        crate::app::tests::edited(&mut app, 0);
        found(&mut app);
        assert!(line(&app, 0).colors.is_empty());
        while line(&app, 0).colors.is_empty() {
            file_colored(&mut app, &events);
        }
        assert_eq!(base(&line(&app, 0)), [("* $a".to_owned(), comment)]);
    }
}
