//! Маршрутизация к строке ввода: открытие, набор, выбор, поиск в файле и замена.

use winit::{
    event::KeyEvent,
    keyboard::{Key, NamedKey, PhysicalKey},
};

use crate::{
    app::App,
    editor::{input_field::KeyOutcome, keys::shortcut},
    paint,
    search::prompt::{Prompt, PromptKind, RowTarget, asked},
    text::{Text, t},
    vcs::{Git, branch_review::Target, git},
};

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
            && let Some(prompt) = self.find.prompt_mut().filter(|prompt| prompt.ask == ask)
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
            (None, PromptKind::Grep) => self.find.grep().query.clone(),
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
    pub(crate) fn prompt_key(
        &mut self,
        key: &Key,
        place: PhysicalKey,
        text: Option<&str>,
        repeat: bool,
    ) {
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
        let Some(prompt) = self.find.prompt_mut() else {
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
        match self.find.prompt().map(|prompt| prompt.ask) {
            Some(PromptKind::Find) => self.seek(),
            Some(PromptKind::File | PromptKind::Branch | PromptKind::Checkout) => self.filter(),
            Some(PromptKind::Grep) => self.grep(),
            Some(PromptKind::Create | PromptKind::Rename) => self.file_ops.clear_error(),
            _ => {}
        }
        self.redraw();
    }

    /// Enter в строке ввода; `back` - с Shift.
    pub(crate) fn submit(&mut self, back: bool) {
        match self.find.prompt().map(|prompt| prompt.ask) {
            Some(PromptKind::Find) => self.jump(if back { -1 } else { 1 }),
            Some(PromptKind::Grep) => self.open_line(self.find.grep().picked, back),
            // С Shift файл открывается в соседней панели.
            Some(PromptKind::File) => self.open_hit(self.find.hit(), back),
            Some(PromptKind::Branch) => {
                // Ветка из списка, а без подходящих в списке - набранная как есть.
                let typed = self.find.prompt().map(|prompt| prompt.field.text.clone());
                let picked = self
                    .find
                    .hits()
                    .get(self.find.hit())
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
                let link = self
                    .find
                    .prompt()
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
                    .hits()
                    .get(self.find.hit())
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
            self.find.reset_grep();
            if prompt.ask == PromptKind::Grep {
                self.end_peek(false);
            }
            self.find.clear_found();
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
        if let Some(old) = self.find.replace_prompt(prompt)
            && old.ask != ask
        {
            (self.chrome)
                .forget_opener(crate::chrome::toggle_buttons::OpenOverlay::Prompt(old.ask));
        }
    }

    /// Закрывает строку ввода и отдаёт её; место, открывшее её, забывается.
    pub(crate) fn take_prompt(&mut self) -> Option<Prompt> {
        let prompt = self.find.take_prompt()?;
        (self.chrome).forget_opener(crate::chrome::toggle_buttons::OpenOverlay::Prompt(
            prompt.ask,
        ));

        Some(prompt)
    }
}
