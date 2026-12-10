//! Состояние поиска: строка ввода, переключатели поиска на сеанс, списки найденного (файлы
//! проекта, найденное в файле и по проекту, ветки), предпросмотр найденного.

use crate::app::ask::Never;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::Cursor;

use crate::editor::scroll::{List, WheelInput};
use crate::lang::syntax::Colors;
use crate::paint;
use crate::search::prompt::{Hit, Prompt, PromptKind, RowTarget};
use crate::text::{Phrase, Text, t};

/// Строка ввода и списки поиска: файлы проекта, найденное в файле и по проекту, предпросмотр.
#[derive(Debug, Default)]
pub(crate) struct Finder {
    /// Строка ввода, открытая на месте строки статуса.
    pub(super) prompt: Option<Prompt>,
    /// Список в панели файлов: найденное в проекте или файлы для быстрого открытия.
    pub(super) hits: Vec<Hit>,
    /// Выбранная строка списка и позиция его области просмотра в строках.
    pub(super) hit: usize,
    pub(super) hits_scroll: List,
    /// Панель файлов показывает список, а не дерево.
    pub(super) listing: bool,
    /// Вхождения поиска в показанном файле; их же подсвечивает отрисовка.
    pub(super) found: Arc<Vec<(usize, usize, usize)>>,
    /// Номер текста вкладки, в котором найдены вхождения `found`.
    pub(super) found_in: u64,
    /// Переключатели поиска в файле и по проекту: одни на сеанс.
    pub(super) flags: pepe_core::Flags,
    /// Ошибка в выражении строки поиска: искать нечего.
    pub(super) bad: Option<pepe_core::BadPattern>,
    /// Ответ на последний запрос поиска в файле выделяет ближайшее вхождение.
    pub(super) select: bool,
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

impl Finder {
    /// Открыта строка ввода одного из видов `asks`.
    pub(crate) fn asking(&self, asks: &[PromptKind]) -> bool {
        (self.prompt.as_ref()).is_some_and(|prompt| asks.contains(&prompt.ask))
    }

    /// Строка ввода на месте строки статуса: все, кроме окошек поиска в файле, по проекту,
    /// файлов и символов и поля имени в дереве; `setup_shown` - открыт экран настроек.
    pub(crate) fn status_prompt(&self, setup_shown: bool) -> Option<&Prompt> {
        let modal = self.asking(&[
            PromptKind::Grep,
            PromptKind::Find,
            PromptKind::File,
            PromptKind::Checkout,
            PromptKind::Branch,
        ]);
        // Имя нового и новое имя правятся в строке дерева.
        let tree = self.asking(&[PromptKind::Create, PromptKind::Rename]);

        // Значение настройки правится в поле на экране настроек.
        let inline = setup_shown && self.asking(&[PromptKind::Gitlab]);

        self.prompt().filter(|_| !modal && !inline && !tree)
    }

    /// Клавиши у открытой строки ввода, а не у текста редактора или предпросмотра поиска по
    /// проекту.
    pub(crate) fn typing(&self) -> bool {
        (self.prompt.as_ref()).is_some_and(|prompt| !prompt.in_text) && !self.peeking()
    }

    /// Проект сменился: найденное и файлы прежнего проекта забываются, ответы на запросы
    /// о нём отбрасываются.
    pub(crate) fn forget_project(&mut self) {
        self.grep.clear();
        self.files = Arc::default();
        self.hits.clear();
        self.hit = 0;
        self.hits_scroll.reset();
        self.listing = false;
        self.peek_at = None;
        self.ranked += 1;
    }

    /// Строка `index` окна поиска файла: имя, каталог, куски набранного в имени, место перехода.
    pub(crate) fn hit_row<'a>(&'a self, index: usize, root_name: &'a str) -> paint::FileRow<'a> {
        let hit = &self.hits[index];
        let (name, dir) = hit.parts(root_name);
        let place = match hit.aim {
            RowTarget::File { place, .. } => place,
            _ => None,
        };

        paint::FileRow {
            path: hit.path().unwrap_or(std::path::Path::new("")),
            name,
            dir,
            letters: &hit.letters,
            place,
        }
    }

    /// Надпись на месте пустого списка окна поиска файла и сводка в его подвале.
    pub(crate) fn hit_heading(&self) -> (&'static str, String) {
        let typed = (self.prompt.as_ref()).is_some_and(|prompt| !prompt.field.text.is_empty());
        let empty = match (self.files.is_empty(), typed) {
            (true, _) => t(Text::ReadingFileList),
            (false, false) => t(Text::FileNameHint),
            (false, true) => t(Text::NothingFound),
        };
        let files = self.files.len();
        let total = Phrase::OfFiles {
            found: self.hits.len(),
            files,
        }
        .to_string();

        (empty, total)
    }

    /// Открыто окошко поиска по проекту.
    pub(crate) fn grepping(&self) -> bool {
        self.asking(&[PromptKind::Grep])
    }
    /// Открыт выбор ветки: список - в окошке под кнопкой ветки.
    pub(crate) fn branch_popup(&self) -> bool {
        self.asking(&[PromptKind::Checkout, PromptKind::Branch])
    }
    /// Открыт поиск файла по имени: его список - в окошке посреди редактора.
    pub(crate) fn listing_modal(&self) -> bool {
        self.asking(&[PromptKind::File])
    }
}

impl Finder {
    /// Открытая строка ввода.
    pub(crate) fn prompt(&self) -> Option<&Prompt> {
        self.prompt.as_ref()
    }

    /// Открытая строка ввода для правки её поля.
    pub(super) fn prompt_mut(&mut self) -> Option<&mut Prompt> {
        self.prompt.as_mut()
    }

    /// Список найденного показан в панели файлов.
    pub(crate) fn listing(&self) -> bool {
        self.listing
    }

    pub(crate) fn hits(&self) -> &[Hit] {
        &self.hits
    }

    /// Выбранная строка списка найденного.
    pub(crate) fn hit(&self) -> usize {
        self.hit
    }

    /// Выбрана строка `hit` списка найденного.
    pub(crate) fn pick_hit(&mut self, hit: usize) {
        self.hit = hit;
    }

    /// Верхняя строка прокрутки списка найденного.
    pub(crate) fn hits_top(&self) -> f64 {
        self.hits_scroll.top()
    }

    /// Найденное в показанном файле: строка, начало и конец.
    pub(crate) fn found(&self) -> Arc<Vec<(usize, usize, usize)>> {
        Arc::clone(&self.found)
    }

    /// Окошко поиска по файлу для кадра: `counter` - номер выделенного вхождения и число
    /// вхождений (`App::counter`), `bad` - ошибка в выражении для показа.
    pub(crate) fn findbar_view<'a>(
        &'a self,
        counter: (Option<usize>, usize),
        bad: Option<&'a str>,
    ) -> Option<paint::FindView<'a>> {
        let prompt = self
            .prompt()
            .filter(|prompt| prompt.ask == PromptKind::Find)?;
        let counter =
            Some(counter).filter(|&(_, count)| count > 0 || !prompt.field.text.is_empty());

        Some(paint::FindView {
            input: prompt.field.input(),
            replace: prompt.replace.as_ref().map(|field| field.input()),
            on_replace: prompt.on_replace,
            focus: !prompt.in_text,
            switches: self.switches(),
            counter,
            bad,
        })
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

    #[cfg(test)]
    pub(crate) fn push_hit(&mut self, hit: Hit) {
        self.hits.push(hit);
    }

    /// Шаг доезда прокрутки списков найденного и поиска по проекту; `true` - доезд идёт.
    pub(crate) fn animate_list_scroll(
        &mut self,
        now: Instant,
        hits_page: usize,
        grep_page: usize,
    ) -> bool {
        let hits = self.hits_scroll.step(self.hits.len(), hits_page, now);
        let entries = self.grep.entries().len();

        hits | self.grep.scroll.step(entries, grep_page, now)
    }

    /// Колесо над списком найденного; `true` - список сдвинулся.
    pub(crate) fn wheel_hits(&mut self, wheel: WheelInput, now: Instant, page: usize) -> bool {
        self.hits_scroll.wheel(wheel, now, self.hits.len(), page)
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

    /// Список найденного в панели прячется, клавиши остаются, где были.
    pub(crate) fn hide_listing(&mut self) {
        self.listing = false;
    }

    /// Файлы переехали: строки найденного ведут к новым путям; `moved` - новый путь старого.
    pub(crate) fn hits_moved(&mut self, moved: impl Fn(&Path) -> Option<PathBuf>) {
        for hit in &mut self.hits {
            if let RowTarget::File { path, .. } = &mut hit.aim
                && let Some(new) = moved(path)
            {
                *path = new;
            }
        }
    }
}

/// Имя срока в трассе.
const TYPING_DEADLINE: &str = "набор";

impl crate::app::Component for Finder {
    const PART: crate::app::Part = crate::app::Part::Finder;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    fn on_fact(
        &mut self,
        _: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _: &mut crate::app::Fx<Self>,
    ) {
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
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

    /// Строка ввода закрывается, ответы на начатые поиски отбрасываются.
    fn reset_after_panic(&mut self) {
        (self.prompt, self.peek_at, self.grep.due) = (None, None, None);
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
        assert_eq!(app.parts.find.files.len(), 1);
        app.parts.find.listing = true;
        let start = Cursor { line: 0, column: 0 };
        app.parts.find.peek_at = Some((old.join("a.php"), start, start));
        let ranked = app.parts.find.ranked;
        app.parts.find.forget_project();
        app.parts.files.open_project(new.clone());
        assert!(app.parts.find.files.is_empty() && app.parts.find.hits.is_empty());
        assert!(!app.parts.find.listing && app.parts.find.peek_at.is_none());
        assert!(app.parts.find.ranked > ranked);
        // Список прежнего проекта, дочитанный после смены, отбрасывается.
        app.files(&old, vec!["a.php".into()], false);
        assert!(app.parts.find.files.is_empty());
        app.files(&new, vec!["b.php".into()], false);
        assert_eq!(*app.parts.find.files, ["b.php"]);
    }
}
