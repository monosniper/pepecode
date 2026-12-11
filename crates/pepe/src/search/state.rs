//! Состояние поиска: переключатели поиска на сеанс, найденное в файле и по проекту, файлы
//! проекта для поиска по имени, предпросмотр найденного.

use crate::app::ask::Never;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::Cursor;

use crate::editor::scroll::WheelInput;
use crate::lang::syntax::Colors;
use crate::search::prompt::PromptKind;
use crate::text::Phrase;

/// Поиск: в показанном файле, по проекту, файла по имени.
#[derive(Debug, Default)]
pub(crate) struct Search {
    /// Вхождения поиска в показанном файле; их же подсвечивает отрисовка.
    pub(super) found: Arc<Vec<(usize, usize, usize)>>,
    /// Номер текста вкладки, в котором найдены вхождения `found`.
    pub(super) found_in: u64,
    /// Переключатели поиска в файле и по проекту: одни на сеанс.
    pub(super) flags: pepe_core::Flags,
    /// Ошибка в выражении строки поиска: искать нечего.
    pub(super) bad: Option<pepe_core::BadPattern>,
    /// Идёт поиск в файле (правка показанного текста ищет заново): ответ на последний запрос
    /// выделяет ближайшее вхождение (`Some(true)`) или оставляет выделение.
    pub(super) select: Option<bool>,
    /// Номер последнего запроса поиска в файле: ответы на прежние отбрасываются.
    pub(super) searched: crate::infra::work_queue::Latest,
    /// Окошко поиска по проекту: найденное и выбранное.
    pub(super) grep: crate::search::project_search::Grep,
    /// Файлы проекта для быстрого открытия, пути от его корня.
    pub(super) files: Arc<Vec<String>>,
    /// Номер последнего запроса быстрого открытия файла: ответы на прежние отбрасываются.
    pub(super) ranked: u64,
    /// Место, на которое встанет предпросмотр поиска, когда покажется его файл: файл, начало
    /// и конец найденного.
    pub(super) peek_at: Option<(PathBuf, Cursor, Cursor)>,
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

    /// Число файлов проекта для поиска по имени.
    pub(crate) fn file_count(&self) -> usize {
        self.files.len()
    }

    /// Найденное в показанном файле: строка, начало и конец.
    pub(crate) fn found(&self) -> Arc<Vec<(usize, usize, usize)>> {
        Arc::clone(&self.found)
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

    /// Клавиши - у строки ввода, а не у редактора предпросмотра.
    pub(crate) fn unfocus_peek(&mut self) {
        if let Some(peek) = &mut self.grep.peek {
            peek.focused = false;
        }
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

/// Имя срока в трассе.
const TYPING_DEADLINE: &str = "набор";

impl crate::app::Component for Search {
    const PART: crate::app::Part = crate::app::Part::Search;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    /// Показанный текст сменился при поиске в файле (`Edited`, после сброса `Texts` - `Resynced`):
    /// вхождения ищутся заново, курсор и выделение остаются.
    fn on_fact(
        &mut self,
        fact: &crate::app::Fact,
        _: &mut crate::app::Cx,
        fx: &mut crate::app::Fx<Self>,
    ) {
        use crate::app::Fact;
        let path = match fact {
            Fact::Edited { doc, .. } => Some(doc.path.clone()),
            Fact::Resynced(_) => None,
            _ => return,
        };
        if self.select.is_none() {
            return;
        }
        // мост: Т11а
        fx.legacy("поиск заново", move |app| {
            let shown = app.parts.texts.shown().map(|editor| editor.buffer().path());
            let find = app.parts.prompt.asking(&[PromptKind::Find]);
            if find && (path.is_none() || shown == path.as_deref()) {
                app.parts.search.select_found(false);
                app.search_file();
            }
        });
    }

    fn layers(&self) -> crate::app::Layers {
        let focused = (self.grep.peek.as_ref()).is_some_and(|peek| peek.focused);
        match focused {
            true => crate::app::Layers::default().with(crate::app::Layer::Peek),
            false => crate::app::Layers::default(),
        }
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    /// Поиск по проекту после паузы набора.
    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.grep.due.map(|at| (at, TYPING_DEADLINE))
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, fx: &mut crate::app::Fx<Self>) {
        self.grep.due = None;
        fx.push(crate::app::Effect::Grep);
    }

    /// Ответы на начатые поиски отбрасываются.
    fn reset_after_panic(&mut self) {
        (self.peek_at, self.grep.due) = (None, None);
        self.searched.next();
        self.ranked += 1;
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pepe_core::Cursor;

    #[test]
    fn project_switch_forgets_search_and_files() {
        let (mut app, _events) = crate::app::tests::headless();
        let (old, new) = (PathBuf::from("/old"), PathBuf::from("/new"));
        app.parts.files.open_project(old.clone());
        app.files(&old, vec!["a.php".into()], false);
        assert_eq!(app.parts.search.files.len(), 1);
        app.parts.prompt.listing = true;
        let start = Cursor { line: 0, column: 0 };
        app.parts.search.peek_at = Some((old.join("a.php"), start, start));
        let ranked = app.parts.search.ranked;
        app.parts.search.forget_project();
        app.parts.prompt.forget_project();
        app.parts.files.open_project(new.clone());
        assert!(app.parts.search.files.is_empty() && app.parts.prompt.hits.is_empty());
        assert!(!app.parts.prompt.listing && app.parts.search.peek_at.is_none());
        assert!(app.parts.search.ranked > ranked);
        // Список прежнего проекта, дочитанный после смены, отбрасывается.
        app.files(&old, vec!["a.php".into()], false);
        assert!(app.parts.search.files.is_empty());
        app.files(&new, vec!["b.php".into()], false);
        assert_eq!(*app.parts.search.files, ["b.php"]);
    }
}
