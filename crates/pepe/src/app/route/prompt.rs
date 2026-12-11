//! Маршрутизация к строке ввода: открытие, набор, выбор, поиск в файле и замена.

use pepe_ui::keys::{Act, Context, Mods};

use crate::search::msg::SearchMsg;
use crate::search::prompt::msg::{PromptKind, PromptMsg, RowTarget};
use crate::{
    app::{App, command},
    editor::keys::{CLIPBOARD_BUSY, Exchange, exchange},
    keymap::msg::Press,
    search::prompt::{
        Line,
        keys::{PromptKey, PromptStep},
    },
    text::{Text, t},
    vcs::{Git, branch_review::Target, git},
};

impl App {
    /// Открывает строку ввода старым путём; поиск в файле - `SearchMsg::Open`. Нужен проект.
    pub(crate) fn ask(&mut self, ask: PromptKind) {
        // Другая строка ввода из предпросмотра поиска по проекту закрывает его окошко.
        if self.parts.prompt.grepping() && ask != PromptKind::Grep {
            self.dismiss();
        }
        if !self.parts.files.has_project() {
            return;
        }
        // Поиск по проекту начинается с выделенного текста, если он в одну строку, иначе - с
        // прежнего искомого и его списка.
        let selected = (self.parts.texts.shown())
            .filter(|_| ask == PromptKind::Grep)
            .and_then(one_line_selection);
        let selected = match (selected, ask) {
            (Some(text), _) => text,
            (None, PromptKind::Grep) => self.parts.search.grep().query.clone(),
            (None, _) => String::new(),
        };
        self.open_prompt(Line::new(ask, selected));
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

    /// Нажатие при открытой строке ввода; `false` - строке оно не нужно, а это сочетание окна
    /// с Ctrl или Alt+1: оно идёт мимо строки.
    pub(crate) fn prompt_key(&mut self, press: &Press) -> bool {
        let keymap = &self.parts.config.settings().keymap;
        let global = (press.stroke).and_then(|stroke| keymap.find(stroke, &[Context::Global]));
        let act = press.act;
        if self.parts.prompt.grepping() {
            let page = self.finder_page();
            if self.grep_key(act, press.held(Mods::SHIFT), page) {
                return true;
            }
        }
        // Список под строкой ввода есть у быстрого открытия и выбора ветки.
        let listed =
            self.parts
                .prompt
                .asking(&[PromptKind::File, PromptKind::Branch, PromptKind::Checkout]);
        if listed && self.hit_key(act, false) {
            return true;
        }
        let pressed = PromptKey {
            act,
            global,
            text: press.text.as_deref(),
            repeat: press.repeat,
            mods: press.mods(),
            listed,
        };
        let step = command!(self.prompt, |prompt, fx| prompt.prompt_key(pressed, fx));
        match step.unwrap_or(PromptStep::Nothing) {
            PromptStep::Nothing => {
                let window = press.held(Mods::CTRL) || global == Some(Act::PanelFiles);
                return !(global.is_some() && window);
            }
            PromptStep::Redraw => self.redraw(),
            PromptStep::Refresh => self.refresh(),
            PromptStep::Switch(switch) => self.switch_search(switch),
            PromptStep::ToggleReplace => self.send(PromptMsg::ToggleReplace),
            PromptStep::ReplaceOne => self.send(SearchMsg::ReplaceOne),
            PromptStep::TypedSetting => self.typed_setting(),
            PromptStep::Dismiss => self.dismiss(),
            PromptStep::SelectFound => self.send(SearchMsg::SelectFound),
            PromptStep::Submit(shift) => self.submit(shift),
            PromptStep::Jump(_) => {}
            PromptStep::Copy(cut, text) => self.copy_typed(cut, text),
            PromptStep::Paste(id) => self.paste_typed(id),
        }

        true
    }

    /// Ctrl+C или Ctrl+X (`cut`) в поле строки ввода с выделенным `text`.
    fn copy_typed(&mut self, cut: bool, text: Option<String>) {
        let letter = if cut { 'x' } else { 'c' };
        match exchange(letter, self.parts.board.busy(), text.is_some()) {
            Exchange::Busy => return self.show_notice(CLIPBOARD_BUSY.into()),
            Exchange::Copy { cut } if let (Some(text), true) = (text, self.parts.board.ready()) => {
                self.parts.board.copy_selected(text);
                if cut {
                    self.parts.prompt.cut_typed();
                    self.refresh();
                }
            }
            _ => {}
        }
        self.redraw();
    }

    /// Ctrl+V в поле строки ввода `id`.
    fn paste_typed(&mut self, id: u64) {
        if self.parts.board.busy() {
            return self.show_notice(CLIPBOARD_BUSY.into());
        }
        self.parts
            .board
            .ask_paste(crate::app::PasteTarget::Prompt(id));
    }

    /// Переключатель поиска сменился: поиск в файле - у `Search`, по проекту идёт заново.
    pub(crate) fn switch_search(&mut self, switch: crate::paint::SearchToggle) {
        self.send(SearchMsg::Switch(switch));
        if self.parts.prompt.grepping() {
            self.grep();
        }
    }

    /// Текст в строке ввода изменился: поиск в файле, по проекту и список файлов идут за ним.
    pub(crate) fn refresh(&mut self) {
        match self.parts.prompt.line().map(|prompt| prompt.ask) {
            Some(PromptKind::Find) => {
                self.within(|parts| &mut parts.prompt, |prompt, fx| prompt.retyped(fx));
            }
            Some(PromptKind::File | PromptKind::Branch | PromptKind::Checkout) => self.filter(),
            Some(PromptKind::Grep) => self.grep(),
            Some(PromptKind::Create | PromptKind::Rename) => self.parts.file_ops.clear_error(),
            _ => {}
        }
        self.redraw();
    }

    /// Enter в строке ввода; `back` - с Shift.
    pub(crate) fn submit(&mut self, back: bool) {
        match self.parts.prompt.line().map(|prompt| prompt.ask) {
            Some(PromptKind::Grep) => self.open_line(self.parts.search.grep().picked, back),
            // С Shift файл открывается в соседней панели.
            Some(PromptKind::File) => self.open_hit(self.parts.prompt.hit(), back),
            Some(PromptKind::Branch) => self.submit_branch(),
            Some(PromptKind::Review) => self.submit_review(),
            Some(PromptKind::Checkout) => self.submit_checkout(),
            Some(PromptKind::Chat) => self.tell(),
            Some(PromptKind::Gitlab) => self.typed_setting(),
            Some(PromptKind::Create) => self.create(),
            Some(PromptKind::Rename) => self.rename(),
            Some(PromptKind::Find) | None => {}
        }
    }

    /// Ветка из списка под строкой ввода: имя и из origin ли она.
    fn picked_branch(&self) -> Option<(String, bool)> {
        let hit = self.parts.prompt.hits().get(self.parts.prompt.hit())?;
        match &hit.aim {
            RowTarget::Branch { name, remote } => Some((name.clone(), *remote)),
            _ => None,
        }
    }

    /// Просмотр ветки из списка, а без подходящих в списке - набранной как есть.
    fn submit_branch(&mut self) {
        let typed = self
            .parts
            .prompt
            .line()
            .map(|prompt| prompt.field.text.clone());
        let name = self.picked_branch().map(|(name, _)| name).or(typed);
        self.dismiss();
        name.into_iter()
            .for_each(|name| self.git(Git::View(Target::Branch(name))));
    }

    /// Просмотр изменений по набранной ссылке на них.
    fn submit_review(&mut self) {
        let link = (self.parts.prompt.line())
            .map(|prompt| prompt.field.text.clone())
            .unwrap_or_default();
        self.dismiss();
        match git::review(&link) {
            Some(review) => self.git(Git::View(Target::Review(review))),
            None => self.show_notice(t(Text::NotReviewLink).into()),
        }
    }

    /// Переход на ветку из списка.
    fn submit_checkout(&mut self) {
        let picked = self.picked_branch();
        self.dismiss();
        if let Some((name, remote)) = picked {
            let dirty = self.parts.texts.any_dirty();
            self.git(Git::Checkout {
                name,
                remote,
                dirty,
            });
        }
    }

    /// Закрывает строку ввода: список файлов уступает дереву, идущий поиск по проекту остаётся
    /// без получателя; строку по вопросу закрывает `Prompt`.
    pub(crate) fn dismiss(&mut self) {
        if let Some(prompt) = self.take_prompt() {
            self.parts.search.reset_grep();
            if prompt.ask == PromptKind::Grep {
                self.end_peek(false);
            }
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
    pub(crate) fn open_prompt(&mut self, prompt: Line) {
        self.dismiss_asked();
        let ask = prompt.ask;
        if let Some(old) = self.parts.prompt.replace_line(prompt)
            && old.ask != ask
        {
            (self.parts.chrome)
                .forget_opener(crate::chrome::toggle_buttons::OpenOverlay::Prompt(old.ask));
        }
    }

    /// Закрывает строку ввода старого пути и отдаёт её; место, открывшее её, забывается.
    pub(crate) fn take_prompt(&mut self) -> Option<Line> {
        self.dismiss_asked();
        let prompt = self.parts.prompt.take_line()?;
        (self.parts.chrome).forget_opener(crate::chrome::toggle_buttons::OpenOverlay::Prompt(
            prompt.ask,
        ));

        Some(prompt)
    }

    /// Строку по вопросу закрывает `Prompt`: спросившему - `Dismissed`.
    fn dismiss_asked(&mut self) {
        if self.parts.prompt.by_question() {
            self.send(PromptMsg::Dismiss);
        }
    }
}

/// Выделенный текст `editor`, если он в одну строку.
fn one_line_selection(editor: &pepe_core::Editor) -> Option<String> {
    let (start, end) = editor.selection()?;

    (start.line == end.line)
        .then(|| editor.selected_text())
        .flatten()
}
