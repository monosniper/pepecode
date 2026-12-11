//! Строка ввода на месте строки статуса и в окошках: поиск в файле, поиск по проекту (у обоих -
//! поле замены и переключатели по Alt+C, Alt+W, Alt+R), быстрое открытие файла, символы, ветки;
//! список найденного в панели. Компонент `Prompt` - строка ввода и списки под ней.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::Cursor;

use crate::app::ask::Never;
use crate::editor::input_field::Field;
use crate::editor::scroll::{List, WheelInput};
use crate::paint;
use crate::text::{Phrase, Text, t};

pub(crate) mod branches;
pub(crate) mod files;
pub(crate) mod find_in_file;
pub(crate) mod keys;
pub(crate) mod replace;

pub(crate) use files::walk;

/// О чём спрашивает строка ввода.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PromptKind {
    /// Поиск в показанном файле.
    Find,
    /// Поиск по файлам проекта.
    Grep,
    /// Открытие файла проекта по части имени.
    File,
    /// Имя нового файла или каталога.
    Create,
    /// Новое имя файла или каталога.
    Rename,
    /// Ветка из origin для быстрого просмотра.
    Branch,
    /// Ветка, на которую переключается проект: локальная либо из origin.
    Checkout,
    /// Ссылка на merge request или pull request.
    Review,
    /// Сообщение Claude.
    Chat,
    /// Узел GitLab: значение настройки с экрана настроек.
    Gitlab,
}

impl PromptKind {
    /// Подпись строки ввода в строке статуса или заголовок её окошка.
    pub(crate) fn label(self) -> &'static str {
        match self {
            PromptKind::Find => t(Text::AskFind),
            PromptKind::Grep => t(Text::AskGrep),
            PromptKind::File => t(Text::AskFile),
            PromptKind::Branch => t(Text::AskBranch),
            PromptKind::Checkout => t(Text::AskCheckout),
            PromptKind::Review => t(Text::AskReview),
            PromptKind::Chat => "Claude",
            PromptKind::Gitlab => t(Text::AskGitlab),
            PromptKind::Create | PromptKind::Rename => t(Text::Name),
        }
    }
}

/// Строка ввода на месте строки статуса.
#[derive(Debug)]
pub(crate) struct Line {
    pub(crate) ask: PromptKind,
    pub(crate) field: Field,
    /// Поле замены у поиска в файле и по проекту, если строка замены открыта.
    pub(crate) replace: Option<Field>,
    /// Клавиши у поля замены, а не у поля поиска.
    pub(crate) on_replace: bool,
    /// Клавиши у текста редактора, строка поиска в файле открыта: меняет `App::find_keys`.
    pub(crate) in_text: bool,
    /// Номер строки ввода, свой у каждой открытой: по нему ответ буфера обмена находит ту,
    /// что его просила.
    pub(crate) id: u64,
}

impl Line {
    /// Строка ввода вопроса `ask` с текстом `text`; курсор - в конце.
    pub(crate) fn new(ask: PromptKind, text: String) -> Self {
        Self {
            ask,
            field: Field::new(text),
            replace: None,
            on_replace: false,
            in_text: false,
            id: 0,
        }
    }

    /// Поле с номером `id` в карте кадра: при открытой строке замены 1 - поле замены, иначе
    /// поле строки ввода (на экране настроек номер - строка настройки).
    pub(crate) fn field(&self, id: usize) -> &Field {
        match (id, &self.replace) {
            (1, Some(replace)) => replace,
            _ => &self.field,
        }
    }

    pub(in crate::search) fn field_mut(&mut self, id: usize) -> &mut Field {
        match (id, &mut self.replace) {
            (1, Some(replace)) => replace,
            _ => &mut self.field,
        }
    }

    /// Поле, у которого клавиши.
    pub(in crate::search) fn typing(&mut self) -> &mut Field {
        match (self.on_replace, &mut self.replace) {
            (true, Some(replace)) => replace,
            _ => &mut self.field,
        }
    }

    /// Текст замены; без строки замены - `None`.
    pub(crate) fn with(&self) -> Option<&str> {
        self.replace.as_ref().map(|field| field.text.as_str())
    }
}

/// Строка списка: подпись и то, к чему она ведёт.
#[derive(Debug)]
pub struct Hit {
    pub(crate) label: String,
    pub(crate) aim: RowTarget,
    /// Номера символов набранного в имени: считаются, когда список предложен.
    pub(crate) letters: Vec<usize>,
}

/// К чему ведёт строка списка.
#[derive(Debug)]
pub enum RowTarget {
    /// Файл и место в нём, на которое встаёт курсор.
    File {
        path: PathBuf,
        place: Option<Cursor>,
    },
    /// Ветка; `remote` - есть только в origin.
    Branch { name: String, remote: bool },
    /// Заголовок группы: не выбирается.
    Title,
}

impl Hit {
    /// Строка о файле `path`, с местом `place` в нём.
    pub(crate) fn file(label: String, path: PathBuf, place: Option<Cursor>) -> Self {
        Self {
            label,
            aim: RowTarget::File { path, place },
            letters: Vec::new(),
        }
    }

    /// Имя файла строки в окошке поиска файла и каталог, где он лежит (у файла в корне -
    /// `root_name`).
    pub(crate) fn parts<'a>(&'a self, root_name: &'a str) -> (&'a str, &'a str) {
        let (dir, name) = (self.label.rsplit_once('/')).unwrap_or(("", &self.label));

        (name, if dir.is_empty() { root_name } else { dir })
    }

    /// Файл, к которому ведёт строка, если она о файле.
    pub(crate) fn path(&self) -> Option<&Path> {
        match &self.aim {
            RowTarget::File { path, .. } => Some(path),
            _ => None,
        }
    }
}

/// Строка ввода, которую открывает действие `act`.
pub(crate) fn asked(act: pepe_ui::keys::Act) -> Option<PromptKind> {
    use pepe_ui::keys::Act;
    match act {
        Act::FindInFile => Some(PromptKind::Find),
        Act::FindProject => Some(PromptKind::Grep),
        Act::FindFile => Some(PromptKind::File),
        Act::GitBranches => Some(PromptKind::Branch),
        Act::GitCheckout => Some(PromptKind::Checkout),
        Act::GitReview => Some(PromptKind::Review),
        _ => None,
    }
}

/// Строка ввода и список под ней: в окошке, во всплывающем списке веток, в панели файлов.
#[derive(Debug, Default)]
pub(crate) struct Prompt {
    /// Строка ввода, открытая на месте строки статуса или в окошке.
    pub(super) line: Option<Line>,
    /// Список в панели файлов, окошке поиска файла или списке веток.
    pub(super) hits: Vec<Hit>,
    /// Выбранная строка списка и позиция его области просмотра в строках.
    pub(super) hit: usize,
    pub(super) hits_scroll: List,
    /// Панель файлов показывает список, а не дерево.
    pub(super) listing: bool,
    /// Номер следующей открытой строки ввода.
    next: u64,
}

impl Prompt {
    /// Открыта строка ввода одного из видов `asks`.
    pub(crate) fn asking(&self, asks: &[PromptKind]) -> bool {
        (self.line.as_ref()).is_some_and(|line| asks.contains(&line.ask))
    }

    /// Строка ввода на месте строки статуса: все, кроме окошек поиска в файле, по проекту,
    /// файлов и символов и поля имени в дереве; `setup_shown` - открыт экран настроек.
    pub(crate) fn status_prompt(&self, setup_shown: bool) -> Option<&Line> {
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

        self.line().filter(|_| !modal && !inline && !tree)
    }

    /// Клавиши у поля открытой строки ввода, а не у текста редактора; предпросмотр поиска по
    /// проекту - у `Search::peeking`.
    pub(crate) fn typing(&self) -> bool {
        (self.line.as_ref()).is_some_and(|line| !line.in_text)
    }

    /// Проект сменился: список найденного прежнего проекта забывается.
    pub(crate) fn forget_project(&mut self) {
        self.hits.clear();
        self.hit = 0;
        self.hits_scroll.reset();
        self.listing = false;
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

    /// Надпись на месте пустого списка окна поиска файла и сводка в его подвале; `files` -
    /// число файлов проекта.
    pub(crate) fn hit_heading(&self, files: usize) -> (&'static str, String) {
        let typed = (self.line.as_ref()).is_some_and(|line| !line.field.text.is_empty());
        let empty = match (files == 0, typed) {
            (true, _) => t(Text::ReadingFileList),
            (false, false) => t(Text::FileNameHint),
            (false, true) => t(Text::NothingFound),
        };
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

    /// Открытая строка ввода.
    pub(crate) fn line(&self) -> Option<&Line> {
        self.line.as_ref()
    }

    /// Открытая строка ввода для правки её поля.
    pub(super) fn line_mut(&mut self) -> Option<&mut Line> {
        self.line.as_mut()
    }

    /// Текст поля открытой строки ввода становится `text`.
    pub(crate) fn set_text(&mut self, text: String) {
        if let Some(line) = &mut self.line {
            line.field.set(text);
        }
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

    /// Окошко поиска по файлу для кадра: `counter` - номер выделенного вхождения и число
    /// вхождений (`App::counter`), `bad` - ошибка в выражении для показа, `switches` -
    /// переключатели поиска.
    pub(crate) fn findbar_view<'a>(
        &'a self,
        counter: (Option<usize>, usize),
        bad: Option<&'a str>,
        switches: [bool; 3],
    ) -> Option<paint::FindView<'a>> {
        let line = self.line().filter(|line| line.ask == PromptKind::Find)?;
        let counter = Some(counter).filter(|&(_, count)| count > 0 || !line.field.text.is_empty());

        Some(paint::FindView {
            input: line.field.input(),
            replace: line.replace.as_ref().map(|field| field.input()),
            on_replace: line.on_replace,
            focus: !line.in_text,
            switches,
            counter,
            bad,
        })
    }

    #[cfg(test)]
    pub(crate) fn push_hit(&mut self, hit: Hit) {
        self.hits.push(hit);
    }

    /// Шаг доезда прокрутки списка найденного; `true` - доезд идёт.
    pub(crate) fn animate_hits(&mut self, now: Instant, page: usize) -> bool {
        self.hits_scroll.step(self.hits.len(), page, now)
    }

    /// Колесо над списком найденного; `true` - список сдвинулся.
    pub(crate) fn wheel_hits(&mut self, wheel: WheelInput, now: Instant, page: usize) -> bool {
        self.hits_scroll.wheel(wheel, now, self.hits.len(), page)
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

    /// Открывает строку ввода `line` вместо открытой; прежняя - в ответе.
    pub(crate) fn replace_line(&mut self, mut line: Line) -> Option<Line> {
        (line.id, self.next) = (self.next, self.next + 1);
        self.line.replace(line)
    }

    /// Список найденного `hits` с выбором на первой строке; `listing` - в панели файлов.
    pub(crate) fn offer_hits(&mut self, hits: Vec<Hit>, listing: bool) {
        (self.hits, self.hit, self.listing) = (hits, 0, listing);
        self.hits_scroll.reset();
    }

    /// Список найденного прокручивается к выбранной строке среди `page` видимых.
    pub(crate) fn reveal_hit(&mut self, page: usize) {
        self.hits_scroll.show(self.hit, page);
    }

    /// Закрывает строку ввода и отдаёт её.
    pub(crate) fn take_line(&mut self) -> Option<Line> {
        self.line.take()
    }
}

impl crate::app::Component for Prompt {
    const PART: crate::app::Part = crate::app::Part::Prompt;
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
        use crate::app::{Layer, Layers};
        let layers = [
            (self.typing(), Layer::Prompt),
            (self.listing, Layer::PromptList),
            (self.asking(&[PromptKind::Find]), Layer::Search),
        ];

        (layers.into_iter())
            .filter(|(on, _)| *on)
            .fold(Layers::default(), |all, (_, layer)| all.with(layer))
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {}

    /// Строка ввода закрывается; список в панели остаётся.
    fn reset_after_panic(&mut self) {
        self.line = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{press, press_ru};

    #[test]
    fn undo_in_the_prompt_leaves_the_tab_alone() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        app.parts
            .texts
            .apply(app.parts.panes.get(0), pepe_core::Command::Type("b".into()));
        app.ask(PromptKind::Find);
        press(&mut app, "X");
        // Ctrl+Z в русской раскладке: Я на месте Z.
        press_ru(&mut app, "Ctrl+я");
        assert_eq!(app.parts.prompt.line().unwrap().field.text, "");
        press(&mut app, "Ctrl+Z");
        assert_eq!(crate::app::tests::text(&app), "ba");
        press(&mut app, "Ctrl+Y");
        assert_eq!(app.parts.prompt.line().unwrap().field.text, "x");
        assert_eq!(crate::app::tests::text(&app), "ba");
    }

    #[test]
    fn alt_letters_flip_switches_and_ctrl_r_toggles_the_replace_row() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        app.ask(PromptKind::Find);
        // Буква по месту клавиши: Ц в русской раскладке - на месте W.
        press(&mut app, "Alt+C");
        press_ru(&mut app, "Alt+ц");
        press(&mut app, "Alt+R");
        assert_eq!(app.parts.search.switches(), [true, true, true]);
        press(&mut app, "Alt+C");
        assert_eq!(app.parts.search.switches(), [false, true, true]);
        assert_eq!(app.parts.prompt.line().unwrap().field.text, "");
        press(&mut app, "Ctrl+R");
        assert!(app.parts.prompt.line().unwrap().on_replace);
        press(&mut app, "X");
        press(&mut app, "Tab");
        press(&mut app, "Y");
        let prompt = app.parts.prompt.line().unwrap();
        assert_eq!(
            (prompt.field.text.as_str(), prompt.with()),
            ("y", Some("x"))
        );
        press(&mut app, "Ctrl+R");
        assert!(app.parts.prompt.line().unwrap().replace.is_none());
    }
}
