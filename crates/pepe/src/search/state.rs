//! Состояние поиска: переключатели поиска на сеанс, найденное в файле и по проекту, файлы
//! проекта для поиска по имени, предпросмотр найденного.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::Cursor;

use crate::editor::scroll::WheelInput;
use crate::lang::syntax::Colors;
use crate::text::Phrase;

/// Поиск: в показанном файле, по проекту, файла по имени.
#[derive(Debug, Default)]
pub(crate) struct Search {
    /// Переключатели поиска в файле и по проекту: одни на сеанс.
    pub(super) flags: pepe_core::Flags,
    /// Ошибка в выражении строки поиска: искать нечего.
    pub(super) bad: Option<pepe_core::BadPattern>,
    /// Окошко поиска по проекту: найденное и выбранное.
    pub(super) grep: crate::search::project_search::Grep,
    /// Файлы проекта для быстрого открытия, пути от его корня.
    pub(super) files: Arc<Vec<String>>,
    /// Номер последнего ранжирования быстрого открытия файла: ответы на прежние отбрасываются.
    pub(super) ranked: u64,
    /// Набранное в строке поиска файла и номер набора.
    pub(super) typed_file: (String, u64),
    /// Место, на которое встанет предпросмотр поиска, когда покажется его файл: файл, начало
    /// и конец найденного.
    pub(super) peek_at: Option<(PathBuf, Cursor, Cursor)>,
    /// Поиск в показанном файле.
    pub(super) find: crate::search::finder::Find,
}

impl Search {
    /// Проект сменился: найденное и файлы прежнего проекта забываются, ответы на запросы
    /// о нём отбрасываются.
    pub(crate) fn forget_project(&mut self) {
        self.grep.clear();
        self.files = Arc::default();
        self.peek_at = None;
        self.ranked += 1;
    }

    /// Включены ли учёт регистра, целое слово и регулярное выражение.
    pub(crate) fn switches(&self) -> [bool; 3] {
        let flags = self.flags;

        [flags.case, flags.word, flags.regex]
    }

    /// Ошибка в выражении строки поиска для показа.
    pub(crate) fn bad(&self) -> Option<String> {
        let pepe_core::BadPattern { at, problem } = self.bad?;

        Some(Phrase::BadPattern { at, problem }.to_string())
    }

    /// Поиск по проекту для чтения: найденное, предпросмотр, сроки.
    pub(crate) fn grep(&self) -> &crate::search::project_search::Grep {
        &self.grep
    }

    /// Цвета строк файла `path` готовы: его строки в найденном по проекту перекрашиваются.
    /// `true` - такие строки есть.
    pub(crate) fn recolor(&mut self, path: &std::path::Path, colors: &Colors) -> bool {
        self.grep.recolor(path, colors)
    }

    /// Шаг доезда прокрутки списка поиска по проекту; `true` - доезд идёт.
    pub(crate) fn animate_grep(&mut self, now: Instant, page: usize) -> bool {
        let entries = self.grep.entries().len();

        self.grep.scroll.step(entries, page, now)
    }

    /// Колесо над окошком поиска по проекту; `true` - список сдвинулся.
    pub(crate) fn wheel_grep(&mut self, wheel: WheelInput, now: Instant, page: usize) -> bool {
        let count = self.grep.entries().len();
        self.grep.scroll.wheel(wheel, now, count, page)
    }

    /// Файл `path` прочитан; `true` - его открывал поиск по проекту.
    pub(crate) fn loaded(&mut self, path: &Path) -> bool {
        self.grep.loading.remove(path)
    }

    /// Файлы проекта изменились: найденное по проекту устарело.
    pub(crate) fn mark_stale(&mut self) {
        self.grep.mark_stale();
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pepe_core::Cursor;

    #[test]
    fn project_switch_forgets_search_and_files() {
        use crate::files::msg::FilesMsg;
        use crate::search::msg::SearchMsg;
        let (mut app, _events) = crate::app::tests::headless();
        let (old, new) = (PathBuf::from("/old"), PathBuf::from("/new"));
        let files = |root: &PathBuf, name: &str| SearchMsg::Files {
            root: root.clone(),
            files: vec![name.into()],
            cut: false,
        };
        app.send(FilesMsg::OpenProject(old.clone()));
        app.send(files(&old, "a.php"));
        assert_eq!(app.parts.search.files.len(), 1);
        app.parts.prompt.listing = true;
        let start = Cursor { line: 0, column: 0 };
        app.parts.search.peek_at = Some((old.join("a.php"), start, start));
        let ranked = app.parts.search.ranked;
        app.parts.search.forget_project();
        app.send(FilesMsg::OpenProject(new.clone()));
        assert!(app.parts.search.files.is_empty() && app.parts.prompt.hits.is_empty());
        assert!(!app.parts.prompt.listing && app.parts.search.peek_at.is_none());
        assert!(app.parts.search.ranked > ranked);
        // Список прежнего проекта, дочитанный после смены, отбрасывается.
        app.send(files(&old, "a.php"));
        assert!(app.parts.search.files.is_empty());
        app.send(files(&new, "b.php"));
        assert_eq!(*app.parts.search.files, ["b.php"]);
    }
}
