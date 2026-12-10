//! Строка ввода на месте строки статуса и в окошках: поиск в файле, поиск по проекту (у обоих -
//! поле замены и переключатели по Alt+C, Alt+W, Alt+R), быстрое открытие файла, символы, ветки;
//! список найденного в панели.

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

use crate::paint;
use crate::text::{Text, t};
use crate::vcs::{Git, branch_review::Target, git};
use crate::{
    app::App,
    editor::{
        input_field::{Field, KeyOutcome},
        keys::shortcut,
    },
};

mod branches;
pub(crate) mod files;
mod find_in_file;
mod replace;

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

    pub(crate) fn field_mut(&mut self, id: usize) -> &mut Field {
        match (id, &mut self.replace) {
            (1, Some(replace)) => replace,
            _ => &mut self.field,
        }
    }

    /// Поле, у которого клавиши.
    pub(crate) fn typing(&mut self) -> &mut Field {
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

impl App {
    /// Открывает строку ввода. Поиск в файле требует показанного текста, остальное - проекта.
    pub(crate) fn ask(&mut self, ask: PromptKind) {
        // Другая строка ввода из предпросмотра поиска по проекту закрывает его окошко.
        if self.find.grepping() && ask != PromptKind::Grep {
            self.dismiss();
        }
        let text = self
            .tabs
            .shown()
            .is_some_and(|editor| editor.buffer().is_supported());
        if (ask == PromptKind::Find && !text)
            || (ask != PromptKind::Find && !self.files.has_project())
        {
            return;
        }
        // Поиск начинается с выделенного текста, если он в одну строку.
        let one_line = |editor: &&pepe_core::Editor| {
            (editor.selection()).is_some_and(|(start, end)| start.line == end.line)
        };
        let selected = self
            .tabs
            .shown()
            .filter(|_| matches!(ask, PromptKind::Find | PromptKind::Grep))
            .filter(one_line)
            .and_then(|editor| editor.selected_text());
        // Открытая строка поиска в файле забирает клавиши у текста в поле поиска: выделенное
        // подставляется в него, без выделения искомое прежнее.
        if ask == PromptKind::Find
            && let Some(prompt) = (self.find.prompt.as_mut()).filter(|prompt| prompt.ask == ask)
        {
            if let Some(text) = selected {
                prompt.field.set(text);
            }
            prompt.on_replace = false;
            self.find_keys(false);

            return self.refresh();
        }
        // Поиск по проекту без выделения открывается с прежним искомым и его списком.
        let selected = match (selected, ask) {
            (Some(text), _) => text,
            (None, PromptKind::Grep) => self.find.grep.query.clone(),
            (None, _) => String::new(),
        };
        if ask == PromptKind::Find {
            self.trace();
        }
        self.open_prompt(Prompt::new(ask, selected));
        match ask {
            PromptKind::File => self.index(),
            PromptKind::Branch => self.git(Git::Branches),
            PromptKind::Checkout => {
                self.git(Git::Branches);
                self.git(Git::Heads);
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
        let listed =
            self.find
                .asking(&[PromptKind::File, PromptKind::Branch, PromptKind::Checkout]);
        if listed && self.hit_key(key, false) {
            return;
        }
        let Some(prompt) = &mut self.find.prompt else {
            return;
        };
        let searching = matches!(prompt.ask, PromptKind::Find | PromptKind::Grep);
        // Переключатели поиска - Alt с буквой по месту клавиши.
        let switch = match letter {
            Some('c') => Some(paint::SearchToggle::Case),
            Some('w') => Some(paint::SearchToggle::Word),
            Some('r') => Some(paint::SearchToggle::Regex),
            _ => None,
        };
        if let Some(switch) =
            switch.filter(|_| searching && modifiers.alt_key() && !modifiers.control_key())
        {
            return self.switch(switch);
        }
        // Строку замены открывает и закрывает её сочетание: Ctrl+R в файле, Ctrl+Shift+R по
        // проекту.
        let replacer = if modifiers.shift_key() {
            PromptKind::Grep
        } else {
            PromptKind::Find
        };
        if modifiers.control_key() && letter == Some('r') && prompt.ask == replacer {
            return self.toggle_replace();
        }
        match key {
            Key::Named(NamedKey::Tab) if prompt.replace.is_some() => {
                prompt.on_replace = !prompt.on_replace;
                return self.redraw();
            }
            Key::Named(NamedKey::Enter) if prompt.ask == PromptKind::Find && prompt.on_replace => {
                return self.replace_one();
            }
            // Набранное в поле настройки не теряется ни одним путём закрытия.
            Key::Named(NamedKey::Escape) if prompt.ask == PromptKind::Gitlab => {
                return self.typed_setting();
            }
            Key::Named(NamedKey::Escape) => return self.dismiss(),
            Key::Named(NamedKey::Enter)
                if prompt.ask == PromptKind::Find && modifiers.alt_key() =>
            {
                return self.select_found();
            }
            // Удержание Enter не запускает поиск по проекту раз за разом.
            Key::Named(NamedKey::Enter) if listed || !repeat || prompt.ask == PromptKind::Find => {
                return self.submit(modifiers.shift_key());
            }
            Key::Named(NamedKey::Enter) => return,
            // По вхождениям поиска в файле ходят и стрелки, и F3.
            Key::Named(NamedKey::ArrowDown) if prompt.ask == PromptKind::Find => {
                return self.jump(1);
            }
            Key::Named(NamedKey::ArrowUp) if prompt.ask == PromptKind::Find => {
                return self.jump(-1);
            }
            Key::Named(NamedKey::F3) if prompt.ask == PromptKind::Find => {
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
        match prompt.typing().key(key, text, letter, modifiers) {
            KeyOutcome::Passed => return,
            KeyOutcome::Moved => return self.redraw(),
            KeyOutcome::Edited => {}
            KeyOutcome::Copy(cut) => {
                let text = prompt.typing().selected_text();
                match crate::editor::keys::exchange(
                    if cut { 'x' } else { 'c' },
                    self.pasting.is_some(),
                    text.is_some(),
                ) {
                    crate::editor::keys::Exchange::Busy => {
                        return self.show_notice(crate::editor::keys::CLIPBOARD_BUSY.into());
                    }
                    crate::editor::keys::Exchange::Copy { cut } => {
                        if let (Some(text), Some(clipboard)) = (text, &self.clipboard) {
                            clipboard.copy(text);
                            self.line_copy = None;
                            if cut {
                                prompt.typing().erase(true, false);
                                self.refresh();
                            }
                        }
                    }
                    _ => {}
                }
                return self.redraw();
            }
            KeyOutcome::Paste => {
                if self.pasting.is_some() {
                    return self.show_notice(crate::editor::keys::CLIPBOARD_BUSY.into());
                }
                if let Some(clipboard) = &self.clipboard {
                    self.pasting = Some(crate::app::PasteTarget::Prompt(prompt.id));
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
            Some(PromptKind::Find) => self.seek(),
            Some(PromptKind::File | PromptKind::Branch | PromptKind::Checkout) => self.filter(),
            Some(PromptKind::Grep) => self.grep(),
            Some(PromptKind::Create | PromptKind::Rename) => self.file_ops.clear_error(),
            _ => {}
        }
        self.redraw();
    }

    /// Enter в строке ввода; `back` - с Shift.
    fn submit(&mut self, back: bool) {
        match self.find.prompt.as_ref().map(|prompt| prompt.ask) {
            Some(PromptKind::Find) => self.jump(if back { -1 } else { 1 }),
            Some(PromptKind::Grep) => self.open_line(self.find.grep.picked, back),
            // С Shift файл открывается в соседней панели.
            Some(PromptKind::File) => self.open_hit(self.find.hit, back),
            Some(PromptKind::Branch) => {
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
                        RowTarget::Branch { name, .. } => Some(name.clone()),
                        _ => None,
                    });
                let name = picked.or(typed);
                self.dismiss();
                name.into_iter()
                    .for_each(|name| self.git(Git::View(Target::Branch(name))));
            }
            Some(PromptKind::Review) => {
                let link = (self.find.prompt.as_ref())
                    .map(|prompt| prompt.field.text.clone())
                    .unwrap_or_default();
                self.dismiss();
                match git::review(&link) {
                    Some(review) => self.git(Git::View(Target::Review(review))),
                    None => self.show_notice(t(Text::NotReviewLink).into()),
                }
            }
            Some(PromptKind::Checkout) => {
                let picked = self
                    .find
                    .hits
                    .get(self.find.hit)
                    .and_then(|hit| match &hit.aim {
                        RowTarget::Branch { name, remote } => Some((name.clone(), *remote)),
                        _ => None,
                    });
                self.dismiss();
                if let Some((name, remote)) = picked {
                    let dirty = self.tabs.any_dirty();
                    self.git(Git::Checkout {
                        name,
                        remote,
                        dirty,
                    });
                }
            }
            Some(PromptKind::Chat) => self.tell(),
            Some(PromptKind::Gitlab) => self.typed_setting(),
            Some(PromptKind::Create) => self.create(),
            Some(PromptKind::Rename) => self.rename(),
            None => {}
        }
    }

    /// Закрывает строку ввода: подсветка найденного гаснет, список файлов уступает дереву,
    /// идущий поиск по проекту остаётся без получателя.
    pub(crate) fn dismiss(&mut self) {
        if let Some(prompt) = self.take_prompt() {
            self.find.grep.reset();
            if prompt.ask == PromptKind::Grep {
                self.end_peek(false);
            }
            self.find.found = Arc::default();
            if matches!(
                prompt.ask,
                PromptKind::File | PromptKind::Branch | PromptKind::Checkout
            ) {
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
            (self.chrome)
                .forget_opener(crate::chrome::toggle_buttons::OpenOverlay::Prompt(old.ask));
        }
    }

    /// Закрывает строку ввода и отдаёт её; место, открывшее её, забывается.
    pub(crate) fn take_prompt(&mut self) -> Option<Prompt> {
        let prompt = self.find.prompt.take()?;
        (self.chrome).forget_opener(crate::chrome::toggle_buttons::OpenOverlay::Prompt(
            prompt.ask,
        ));

        Some(prompt)
    }
}

/// Строка ввода, которую открывает Ctrl (`shift` - Ctrl+Shift) с буквой `letter`.
fn asked(letter: char, shift: bool) -> Option<PromptKind> {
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
    use winit::keyboard::{KeyCode, ModifiersState};

    #[test]
    fn undo_in_the_prompt_leaves_the_tab_alone() {
        let (mut app, _events) = crate::app::tests::with_tab("a.txt", "a");
        app.tabs[0].apply(pepe_core::Command::Type("b".into()));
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
