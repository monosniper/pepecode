//! Строка ввода на месте строки статуса и в окошках: поиск в файле, поиск по проекту (у обоих -
//! поле замены и переключатели по Alt+C, Alt+W, Alt+R), быстрое открытие файла, символы, ветки;
//! список найденного в панели.

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use pepe_core::Cursor;

use crate::editor::input_field::Field;
use crate::text::{Text, t};

pub(crate) mod branches;
pub(crate) mod files;
pub(crate) mod find_in_file;
pub(crate) mod keys;
pub(crate) mod replace;

pub(crate) use files::walk;

/// О чём спрашивает строка ввода.
#[derive(Clone, Copy, PartialEq)]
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
pub(crate) struct Prompt {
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

impl Prompt {
    /// Строка ввода вопроса `ask` с текстом `text`; курсор - в конце.
    pub(crate) fn new(ask: PromptKind, text: String) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);

        Self {
            ask,
            field: Field::new(text),
            replace: None,
            on_replace: false,
            in_text: false,
            id: NEXT.fetch_add(1, Ordering::Relaxed),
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
pub struct Hit {
    pub(crate) label: String,
    pub(crate) aim: RowTarget,
    /// Номера символов набранного в имени: считаются, когда список предложен.
    pub(crate) letters: Vec<usize>,
}

/// К чему ведёт строка списка.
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

/// Строка ввода, которую открывает Ctrl (`shift` - Ctrl+Shift) с буквой `letter`.
pub(crate) fn asked(letter: char, shift: bool) -> Option<PromptKind> {
    match (letter, shift) {
        ('f', false) => Some(PromptKind::Find),
        ('f', true) => Some(PromptKind::Grep),
        ('n', true) => Some(PromptKind::File),
        ('b', true) => Some(PromptKind::Branch),
        ('g', true) => Some(PromptKind::Checkout),
        ('m', true) => Some(PromptKind::Review),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use winit::keyboard::Key;
    use winit::keyboard::NamedKey;
    use winit::keyboard::PhysicalKey;
    use winit::keyboard::{KeyCode, ModifiersState};

    #[test]
    fn undo_in_the_prompt_leaves_the_tab_alone() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        app.tabs.apply(0, pepe_core::Command::Type("b".into()));
        app.ask(PromptKind::Find);
        let letter = |text: &str| Key::Character(text.into());
        app.prompt_key(
            &letter("x"),
            PhysicalKey::Code(KeyCode::KeyX),
            Some("x"),
            false,
        );
        app.mouse.modifiers_changed(ModifiersState::CONTROL);
        // Ctrl+Z в русской раскладке: Я на месте Z.
        app.prompt_key(&letter("я"), PhysicalKey::Code(KeyCode::KeyZ), None, false);
        assert_eq!(app.find.prompt().unwrap().field.text, "");
        app.prompt_key(&letter("z"), PhysicalKey::Code(KeyCode::KeyZ), None, false);
        assert_eq!(crate::app::tests::text(&app), "ba");
        app.prompt_key(&letter("y"), PhysicalKey::Code(KeyCode::KeyY), None, false);
        assert_eq!(app.find.prompt().unwrap().field.text, "x");
        assert_eq!(crate::app::tests::text(&app), "ba");
    }

    #[test]
    fn alt_letters_flip_switches_and_ctrl_r_toggles_the_replace_row() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        app.ask(PromptKind::Find);
        let press = |app: &mut App, text: &str, code, typed: Option<&str>| {
            let key = Key::Character(text.into());
            app.prompt_key(&key, PhysicalKey::Code(code), typed, false);
        };
        app.mouse.modifiers_changed(ModifiersState::ALT);
        // Буква по месту клавиши: Ц в русской раскладке - на месте W.
        press(&mut app, "c", KeyCode::KeyC, Some("c"));
        press(&mut app, "ц", KeyCode::KeyW, Some("ц"));
        press(&mut app, "r", KeyCode::KeyR, Some("r"));
        assert_eq!(app.find.switches(), [true, true, true]);
        press(&mut app, "c", KeyCode::KeyC, Some("c"));
        assert_eq!(app.find.switches(), [false, true, true]);
        assert_eq!(app.find.prompt().unwrap().field.text, "");
        app.mouse.modifiers_changed(ModifiersState::CONTROL);
        press(&mut app, "r", KeyCode::KeyR, None);
        assert!(app.find.prompt().unwrap().on_replace);
        app.mouse.modifiers_changed(ModifiersState::empty());
        press(&mut app, "x", KeyCode::KeyX, Some("x"));
        let tab = Key::Named(NamedKey::Tab);
        app.prompt_key(&tab, PhysicalKey::Code(KeyCode::Tab), None, false);
        press(&mut app, "y", KeyCode::KeyY, Some("y"));
        let prompt = app.find.prompt().unwrap();
        assert_eq!(
            (prompt.field.text.as_str(), prompt.with()),
            ("y", Some("x"))
        );
        app.mouse.modifiers_changed(ModifiersState::CONTROL);
        press(&mut app, "r", KeyCode::KeyR, None);
        assert!(app.find.prompt().unwrap().replace.is_none());
    }
}
