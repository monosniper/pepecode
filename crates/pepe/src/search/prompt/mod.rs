//! Строка ввода на месте строки статуса и в окошках: поиск в файле, поиск по проекту,
//! быстрое открытие файла, символы, ветки; список найденного в панели.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use pepe_core::Cursor;
use winit::{
    event::KeyEvent,
    keyboard::{Key, NamedKey, PhysicalKey},
};

use crate::text::{Text, t};
use crate::vcs::{branch_review::Target, git};
use crate::{
    app::App,
    editor::{
        input_field::{Field, Keyed},
        keys::shortcut,
    },
};

mod branches;
mod files;
mod find_in_file;

pub(crate) use files::walk;

/// О чём спрашивает строка ввода.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Ask {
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

impl Ask {
    /// Подпись строки ввода в строке статуса или заголовок её окошка.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Ask::Find => t(Text::AskFind),
            Ask::Grep => t(Text::AskGrep),
            Ask::File => t(Text::AskFile),
            Ask::Branch => t(Text::AskBranch),
            Ask::Checkout => t(Text::AskCheckout),
            Ask::Review => t(Text::AskReview),
            Ask::Chat => "Claude",
            Ask::Gitlab => t(Text::AskGitlab),
            Ask::Create | Ask::Rename => t(Text::Name),
        }
    }
}

/// Строка ввода на месте строки статуса.
pub(crate) struct Prompt {
    pub(crate) ask: Ask,
    pub(crate) field: Field,
    /// Номер строки ввода, свой у каждой открытой: по нему ответ буфера обмена находит ту,
    /// что его просила.
    pub(crate) id: u64,
}

impl Prompt {
    /// Строка ввода вопроса `ask` с текстом `text`; курсор - в конце.
    pub(crate) fn new(ask: Ask, text: String) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);

        Self {
            ask,
            field: Field::new(text),
            id: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }
}

/// Строка списка: подпись и то, к чему она ведёт.
pub struct Hit {
    pub(crate) label: String,
    pub(crate) aim: Aim,
    /// Номера символов набранного в имени: считаются, когда список предложен.
    pub(crate) letters: Vec<usize>,
}

/// К чему ведёт строка списка.
pub enum Aim {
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
            aim: Aim::File { path, place },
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
            Aim::File { path, .. } => Some(path),
            _ => None,
        }
    }
}

impl App {
    /// Открывает строку ввода. Поиск в файле требует показанного текста, остальное - проекта.
    pub(crate) fn ask(&mut self, ask: Ask) {
        // Другая строка ввода из предпросмотра поиска по проекту закрывает его окошко.
        if self.find.grepping() && ask != Ask::Grep {
            self.dismiss();
        }
        let text = self
            .tabs
            .shown()
            .is_some_and(|editor| editor.buffer().is_supported());
        if (ask == Ask::Find && !text) || (ask != Ask::Find && !self.files.has_project()) {
            return;
        }
        // Поиск начинается с выделенного текста, если он в одну строку.
        let one_line = |editor: &&pepe_core::Editor| {
            (editor.selection()).is_some_and(|(start, end)| start.line == end.line)
        };
        let selected = self
            .tabs
            .shown()
            .filter(|_| matches!(ask, Ask::Find | Ask::Grep))
            .filter(one_line)
            .and_then(|editor| editor.selected_text());
        // Поиск по проекту без выделения открывается с прежним искомым и его списком.
        let selected = match (selected, ask) {
            (Some(text), _) => text,
            (None, Ask::Grep) => self.find.grep.query.clone(),
            (None, _) => String::new(),
        };
        if ask == Ask::Find {
            self.trace();
        }
        self.open_prompt(Prompt::new(ask, selected));
        match ask {
            Ask::File => self.index(),
            Ask::Branch => self.branches(),
            Ask::Checkout => {
                self.branches();
                self.heads();
            }
            _ => {}
        }
        self.refresh();
    }

    /// Клавиша, нажатая при открытой строке ввода. Мимо строки проходит только Alt+1:
    /// остальные сочетания ждут её закрытия.
    pub(crate) fn typed(&mut self, event: &KeyEvent) {
        let text = event.text.as_deref();
        self.prompt_key(&event.logical_key, event.physical_key, text, event.repeat);
    }

    /// Клавиша `key` на месте `place` с набранным `text`; `repeat` - автоповтор.
    fn prompt_key(&mut self, key: &Key, place: PhysicalKey, text: Option<&str>, repeat: bool) {
        if self.find.grepping() {
            let page = self.finder_page();
            if self.grep_key(key, page) {
                return;
            }
        }
        let modifiers = self.mouse.modifiers();
        let letter = shortcut(key, place);
        // Список под строкой ввода есть у быстрого открытия и выбора ветки.
        let listed = self.find.asking(&[Ask::File, Ask::Branch, Ask::Checkout]);
        if listed && self.hit_key(key, false) {
            return;
        }
        let Some(prompt) = &mut self.find.prompt else {
            return;
        };
        match key {
            // Набранное в поле настройки не теряется ни одним путём закрытия.
            Key::Named(NamedKey::Escape) if prompt.ask == Ask::Gitlab => {
                return self.typed_setting();
            }
            Key::Named(NamedKey::Escape) => return self.dismiss(),
            Key::Named(NamedKey::Enter) if prompt.ask == Ask::Find && modifiers.alt_key() => {
                return self.select_found();
            }
            // Удержание Enter не запускает поиск по проекту раз за разом.
            Key::Named(NamedKey::Enter) if listed || !repeat || prompt.ask == Ask::Find => {
                return self.submit(modifiers.shift_key());
            }
            Key::Named(NamedKey::Enter) => return,
            // По вхождениям поиска в файле ходят и стрелки, и F3.
            Key::Named(NamedKey::ArrowDown) if prompt.ask == Ask::Find => return self.jump(1),
            Key::Named(NamedKey::ArrowUp) if prompt.ask == Ask::Find => return self.jump(-1),
            Key::Named(NamedKey::F3) if prompt.ask == Ask::Find => {
                return self.jump(if modifiers.shift_key() { -1 } else { 1 });
            }
            // Сочетание, открывшее эту строку ввода, закрывает её.
            _ if modifiers.control_key()
                && letter
                    .filter(|letter| !matches!(letter, 'a' | 'c' | 'x' | 'v'))
                    .and_then(|letter| asked(letter, modifiers.shift_key()))
                    == Some(prompt.ask) =>
            {
                return self.dismiss();
            }
            _ => {}
        }
        match prompt.field.key(key, text, letter, modifiers) {
            Keyed::Passed => return,
            Keyed::Moved => return self.redraw(),
            Keyed::Edited => {}
            Keyed::Copy(cut) => {
                let text = prompt.field.selected_text();
                match crate::editor::keys::exchange(
                    if cut { 'x' } else { 'c' },
                    self.pasting.is_some(),
                    text.is_some(),
                ) {
                    crate::editor::keys::Exchange::Busy => {
                        return self.say(crate::editor::keys::CLIPBOARD_BUSY.into());
                    }
                    crate::editor::keys::Exchange::Copy { cut } => {
                        if let (Some(text), Some(clipboard)) = (text, &self.clipboard) {
                            clipboard.copy(text);
                            self.line_copy = None;
                            if cut {
                                prompt.field.erase(true, false);
                                self.refresh();
                            }
                        }
                    }
                    _ => {}
                }
                return self.redraw();
            }
            Keyed::Paste => {
                if self.pasting.is_some() {
                    return self.say(crate::editor::keys::CLIPBOARD_BUSY.into());
                }
                if let Some(clipboard) = &self.clipboard {
                    self.pasting = Some(crate::app::Pasting::Prompt(prompt.id));
                    clipboard.paste();
                }
                return;
            }
        }
        self.refresh();
    }

    /// Текст в строке ввода изменился: поиск в файле и список файлов идут за ним.
    pub(crate) fn refresh(&mut self) {
        match self.find.prompt.as_ref().map(|prompt| prompt.ask) {
            Some(Ask::Find) => self.seek(),
            Some(Ask::File | Ask::Branch | Ask::Checkout) => self.filter(),
            Some(Ask::Grep) => self.grep(),
            Some(Ask::Create | Ask::Rename) => self.file_ops.clear_error(),
            _ => {}
        }
        self.redraw();
    }

    /// Enter в строке ввода; `back` - с Shift.
    fn submit(&mut self, back: bool) {
        match self.find.prompt.as_ref().map(|prompt| prompt.ask) {
            Some(Ask::Find) => self.jump(if back { -1 } else { 1 }),
            Some(Ask::Grep) => self.open_line(self.find.grep.picked, back),
            // С Shift файл открывается в соседней панели.
            Some(Ask::File) => self.open_hit(self.find.hit, back),
            Some(Ask::Branch) => {
                // Ветка из списка, а без подходящих в списке - набранная как есть.
                let typed = self
                    .find
                    .prompt
                    .as_ref()
                    .map(|prompt| prompt.field.text.clone());
                let picked = self
                    .find
                    .hits
                    .get(self.find.hit)
                    .and_then(|hit| match &hit.aim {
                        Aim::Branch { name, .. } => Some(name.clone()),
                        _ => None,
                    });
                let name = picked.or(typed);
                self.dismiss();
                name.into_iter()
                    .for_each(|name| self.view(Target::Branch(name)));
            }
            Some(Ask::Review) => {
                let link = (self.find.prompt.as_ref())
                    .map(|prompt| prompt.field.text.clone())
                    .unwrap_or_default();
                self.dismiss();
                match git::review(&link) {
                    Some(review) => self.view(Target::Review(review)),
                    None => self.say(t(Text::NotReviewLink).into()),
                }
            }
            Some(Ask::Checkout) => {
                let picked = self
                    .find
                    .hits
                    .get(self.find.hit)
                    .and_then(|hit| match &hit.aim {
                        Aim::Branch { name, remote } => Some((name.clone(), *remote)),
                        _ => None,
                    });
                self.dismiss();
                if let Some((name, remote)) = picked {
                    self.checkout(name, remote);
                }
            }
            Some(Ask::Chat) => self.tell(),
            Some(Ask::Gitlab) => self.typed_setting(),
            Some(Ask::Create) => self.create(),
            Some(Ask::Rename) => self.rename(),
            None => {}
        }
    }

    /// Закрывает строку ввода: подсветка найденного гаснет, список файлов уступает дереву,
    /// идущий поиск по проекту остаётся без получателя.
    pub(crate) fn dismiss(&mut self) {
        if let Some(prompt) = self.take_prompt() {
            self.find.grep.reset();
            if prompt.ask == Ask::Grep {
                self.end_peek(false);
            }
            self.find.found = Arc::default();
            if matches!(prompt.ask, Ask::File | Ask::Branch | Ask::Checkout) {
                self.hide_listing();
            }
            self.redraw();
        }
    }

    /// Открывает строку ввода `prompt` вместо открытой; место, открывшее прежнюю другого вида,
    /// забывается.
    pub(crate) fn open_prompt(&mut self, prompt: Prompt) {
        let ask = prompt.ask;
        if let Some(old) = self.find.prompt.replace(prompt)
            && old.ask != ask
        {
            (self.chrome).forget_opener(crate::chrome::toggle_buttons::Opened::Prompt(old.ask));
        }
    }

    /// Закрывает строку ввода и отдаёт её; место, открывшее её, забывается.
    pub(crate) fn take_prompt(&mut self) -> Option<Prompt> {
        let prompt = self.find.prompt.take()?;
        (self.chrome).forget_opener(crate::chrome::toggle_buttons::Opened::Prompt(prompt.ask));

        Some(prompt)
    }
}

/// Строка ввода, которую открывает Ctrl (`shift` - Ctrl+Shift) с буквой `letter`.
fn asked(letter: char, shift: bool) -> Option<Ask> {
    match (letter, shift) {
        ('f', false) => Some(Ask::Find),
        ('f', true) => Some(Ask::Grep),
        ('p', _) | ('n', true) => Some(Ask::File),
        ('b', true) => Some(Ask::Branch),
        ('g', true) => Some(Ask::Checkout),
        ('m', true) => Some(Ask::Review),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::{KeyCode, ModifiersState};

    #[test]
    fn undo_in_the_prompt_leaves_the_tab_alone() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        app.tabs[0].apply(pepe_core::Command::Type("b".into()));
        app.ask(Ask::Find);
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
}
