//! Маршрутизация клавиш: кому нажатие, сочетания редактора, буфер обмена, курсоры.

use pepe_core::{Command, Motion};
use pepe_ui::keys::Mods;
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

use crate::{
    app::{App, PasteTarget},
    editor::{
        commands::ScrollAfter,
        keys::{
            BROWSING, CHATS, KeyOwner, Keys, NOT_EDITABLE, OPENING, UNDER_SETUP,
            clipboard::{CLIPBOARD_BUSY, Exchange, PASTE_DROPPED, exchange, place},
            route, shortcut,
        },
        panes::msg::{Closing, PanesMsg},
    },
    frame::derive,
    keymap::pressed::Pressed,
    lsp::language_servers::Places,
    search::prompt::PromptKind,
    text::{Phrase, Text, t},
};

impl App {
    /// Движение курсора с клавиатуры; `select` (Shift) тянет выделение.
    pub(crate) fn press(&mut self, motion: Motion, select: bool) {
        self.apply_silently(Command::Move { motion, select }, ScrollAfter::Reveal);
    }

    /// Страница вниз (`sign` 1) или вверх (-1): курсор и область просмотра вместе.
    pub(crate) fn turn_page(&mut self, sign: isize, select: bool) {
        // В предпросмотре поиска по проекту страница - его высота, иначе - редактора.
        let page = self.peek_view().map(|view| view.0).or_else(|| {
            let window = self.surface.as_ref()?.window();
            Some(derive::rows(&self.parts, window))
        });
        if let Some(page) = page {
            let lines = sign * page as isize;
            let motion = Motion::Lines(lines);
            self.apply_silently(
                Command::Move { motion, select },
                ScrollAfter::Glide(lines as f64),
            );
        }
    }

    pub(crate) fn key(&mut self, pressed: &Pressed) {
        if self.keys_pressed(pressed) {
            return;
        }
        let key = &pressed.logical;
        // Escape отменяет протяжку вкладки.
        if self.parts.panes.tab_drag().is_some() && *key == Key::Named(NamedKey::Escape) {
            return self.cancel_tab_drag();
        }
        if *key == Key::Named(NamedKey::Escape) && self.cancel_tree_drag() {
            return;
        }
        self.parts.mouse.forget_clicks();
        self.parts.lang.hide_problem_tip();
        self.hide_info();
        let (ctrl, shift, alt) = (
            pressed.mods.has(Mods::CTRL),
            pressed.mods.has(Mods::SHIFT),
            pressed.mods.has(Mods::ALT),
        );
        let plain = !ctrl && !alt && !pressed.mods.has(Mods::SUPER);
        // Список дополнения забирает только свои клавиши; правка слова его сужает, остальные
        // клавиши его закрывают.
        let completing = self
            .parts
            .chrome
            .menu()
            .is_some_and(|menu| menu.completing());
        if completing && self.completion_key(key, plain) {
            return;
        }
        match self.route(pressed) {
            KeyOwner::Menu => return self.menu_key(pressed),
            KeyOwner::Modal => return self.modal_key(pressed),
            KeyOwner::Question => return self.question_key(pressed),
            KeyOwner::Panel => return self.toggle_panel(),
            KeyOwner::Permit(allowed) => {
                // Автоповтор не отвечает на следующий запрос и не доходит до правки текста.
                if !pressed.repeat {
                    self.claude(crate::chat::chats::Claude::Permit(allowed));
                    self.redraw();
                }

                return;
            }
            KeyOwner::Dismiss => return self.dismiss(),
            KeyOwner::Prompt => return self.prompt_key(pressed),
            KeyOwner::Rest => {}
        }
        if self.caret_key(pressed) || self.wrap_key(pressed) {
            return;
        }
        if ctrl && pressed.physical == PhysicalKey::Code(KeyCode::Comma) {
            return self.setup_shortcut(shift);
        }
        if ctrl && let Some(letter) = shortcut(key, pressed.physical) {
            // Удержание клавиши не ставит запись в очередь повторно.
            if letter == 's' && !pressed.repeat && !self.parts.panes.is_empty() {
                // Предупреждение о закрытии вкладки гаснет: после отказа записи закрытие
                // начинается с него заново, а ошибка записи видна в строке статуса.
                self.parts.notice.clear();
                let next = self.parts.guard.save(None);
                self.follow(next);
            } else {
                self.ctrl_letter(letter, pressed);
            }

            return;
        }
        // Ctrl+0 по месту клавиши - размер кода как у интерфейса.
        if ctrl && !shift && pressed.physical == PhysicalKey::Code(KeyCode::Digit0) {
            return self.zoom_code(None);
        }
        // Ctrl+1 и Ctrl+2 по месту клавиши: клавиши - левой или правой панели редактора.
        if ctrl && !shift {
            let right = match pressed.physical {
                PhysicalKey::Code(KeyCode::Digit1) => Some(false),
                PhysicalKey::Code(KeyCode::Digit2) => Some(true),
                _ => None,
            };
            if let Some(right) = right {
                return self.focus_pane(Some(right));
            }
        }
        if ctrl && *key == Key::Named(NamedKey::Tab) {
            return self.cycle(if shift { -1 } else { 1 });
        }
        if self.parts.chrome.setup_shown() {
            return self.setup_key(pressed);
        }
        if crate::project::welcome::is_welcome(&self.parts.files, &self.parts.panes) {
            return self.welcome_key(key.clone(), pressed.repeat);
        }
        // Файл открывается: клавиша, набранная до его показа, правила бы прежний.
        if self.parts.busy.opening() {
            return self.show_notice(OPENING.into());
        }
        if self.parts.panes.browsing() {
            return self.browse(pressed);
        }
        // Escape из редактора тоже возвращает дерево на место списка в панели.
        if self.parts.prompt.listing() && *key == Key::Named(NamedKey::Escape) {
            return self.close_listing();
        }
        // Картинка: `+`, `-`, `0` - масштаб.
        if let Some(text) = &pressed.text
            && self.zoom_key(text)
        {
            return;
        }
        if self.archive_key(key, pressed.repeat) || self.pdf_key(key) || self.find_key(pressed) {
            return;
        }
        match key {
            // Использования того, что под курсором: Alt+F7 и Shift+F12.
            Key::Named(NamedKey::F7) if alt && !pressed.repeat => {
                self.define(Places::References, None)
            }
            Key::Named(NamedKey::F12) if shift && !pressed.repeat => {
                self.define(Places::References, None)
            }
            // F7 без Alt - следующее изменённое место файла, с Shift - предыдущее.
            Key::Named(NamedKey::F7) => self.jump_to_change(if shift { -1 } else { 1 }),
            // Alt+Shift+стрелка - вкладка в левую или правую панель.
            Key::Named(key @ (NamedKey::ArrowLeft | NamedKey::ArrowRight)) if shift && alt => {
                self.move_tab_to_other_pane(
                    self.parts.panes.active(),
                    Some(*key == NamedKey::ArrowRight),
                );
            }
            Key::Named(NamedKey::ArrowLeft) if alt => self.go_back_or_forward(true),
            Key::Named(NamedKey::ArrowRight) if alt => self.go_back_or_forward(false),
            Key::Named(NamedKey::ArrowLeft) if ctrl => self.press(Motion::WordLeft, shift),
            Key::Named(NamedKey::ArrowRight) if ctrl => self.press(Motion::WordRight, shift),
            Key::Named(NamedKey::Home) if ctrl => self.press(Motion::FileStart, shift),
            Key::Named(NamedKey::End) if ctrl => self.press(Motion::FileEnd, shift),
            Key::Named(NamedKey::Escape) => self.hide_signature(),
            // Пока видна подсказка с перегрузками, стрелки вверх и вниз выбирают перегрузку.
            Key::Named(NamedKey::ArrowUp) if self.overloads_shown() => self.turn_signature(-1),
            Key::Named(NamedKey::ArrowDown) if self.overloads_shown() => self.turn_signature(1),
            Key::Named(NamedKey::ArrowLeft) => self.press(Motion::Left, shift),
            Key::Named(NamedKey::ArrowRight) => self.press(Motion::Right, shift),
            Key::Named(NamedKey::ArrowUp) => self.press(Motion::Lines(-1), shift),
            Key::Named(NamedKey::ArrowDown) => self.press(Motion::Lines(1), shift),
            Key::Named(NamedKey::Home) => self.press(Motion::LineStart, shift),
            Key::Named(NamedKey::End) => self.press(Motion::LineEnd, shift),
            Key::Named(NamedKey::PageUp) => self.turn_page(-1, shift),
            Key::Named(NamedKey::PageDown) => self.turn_page(1, shift),
            // Alt+Enter - быстрые исправления сервера у курсора.
            Key::Named(NamedKey::Enter) if alt => self.offer_fixes(),
            Key::Named(NamedKey::Enter) => {
                self.apply_silently(Command::NewLine, ScrollAfter::Reveal)
            }
            // Shift+Tab ничего не вставляет.
            Key::Named(NamedKey::Tab) if shift => {}
            Key::Named(NamedKey::Tab) => self.apply_silently(Command::Indent, ScrollAfter::Reveal),
            Key::Named(NamedKey::Backspace) => {
                let motion = if ctrl { Motion::WordLeft } else { Motion::Left };
                // Открытый список дополнения сужается обратно по стёртому.
                if self.apply(Command::Delete(motion), ScrollAfter::Reveal) && completing {
                    self.complete(None);
                }
            }
            Key::Named(NamedKey::Delete) => {
                let motion = if ctrl {
                    Motion::WordRight
                } else {
                    Motion::Right
                };
                self.apply_silently(Command::Delete(motion), ScrollAfter::Reveal);
            }
            _ => {
                if let Some(text) = &pressed.text
                    && plain
                    && !text.chars().any(char::is_control)
                    && self.apply(Command::Type(text.as_str().into()), ScrollAfter::Reveal)
                {
                    self.complete(Some(text));
                    self.signature_typed(text);
                }
            }
        }
    }

    /// Кто забирает нажатие `pressed` при нынешнем состоянии.
    pub(crate) fn route(&self, pressed: &Pressed) -> KeyOwner {
        route(Keys {
            modal: self.parts.chrome.modal_shown(),
            menu: self
                .parts
                .chrome
                .menu()
                .is_some_and(|menu| !menu.completing()),
            asking: self.question().is_some(),
            ctrl: pressed.mods.has(Mods::CTRL),
            // Место клавиши, а не её символ: сочетание не зависит от раскладки.
            panel: pressed.mods.has(Mods::ALT)
                && pressed.physical == PhysicalKey::Code(KeyCode::Digit1),
            key: &pressed.logical,
            permits: self.parts.talk.permit().is_some(),
            peeking: (self.parts.search).peeking(self.parts.prompt.grepping()),
            prompt: self.parts.prompt.typing()
                && !(self.parts.search).peeking(self.parts.prompt.grepping()),
        })
    }

    /// Сочетание Ctrl с буквой `letter`, кроме записи по Ctrl+S.
    pub(crate) fn ctrl_letter(&mut self, letter: char, pressed: &Pressed) {
        let (shift, repeat) = (pressed.mods.has(Mods::SHIFT), pressed.repeat);
        match letter {
            // Предпросмотр Markdown справа от текста включается и выключается.
            'v' if shift => {
                self.parts.viewers.toggle_preview();
                self.ask_preview();
                self.redraw();
            }
            // Колонка авторов - вид, а не правка: переключается и из панели файлов.
            'a' if pressed.mods.has(Mods::ALT) => self.git(crate::vcs::Git::ToggleBlame),
            'a' if self.parts.panes.browsing() && !self.parts.prompt.listing() => {
                self.parts.files.mark_all();
                self.redraw();
            }
            'c' | 'x' if self.parts.panes.browsing() && !shift && !self.parts.prompt.listing() => {
                self.clip_files(letter == 'x');
            }
            'v' if self.parts.panes.browsing() && !shift && !self.parts.prompt.listing() => {
                self.paste_files()
            }
            'z' | 'y' if self.parts.panes.browsing() && !self.parts.prompt.listing() => {
                self.undo_files(letter == 'z' && !shift);
            }
            'c' if !shift && self.preview_copy() => {}
            'z' | 'y' | 'a' | 'x' | 'v' | 'd' if let Some(refusal) = self.refusal(letter) => {
                self.show_notice(refusal.into());
            }
            // Закрытие вкладки, переход, поиск в файле и копирование - о тексте, скрытом экраном
            // настроек.
            'w' | 'b' | 'f' | 'r' | 'c' if !shift && self.parts.chrome.setup_shown() => {}
            'd' => self.apply_silently(Command::Duplicate, ScrollAfter::Reveal),
            'z' if shift => self.apply_silently(Command::Redo, ScrollAfter::Reveal),
            'z' => self.apply_silently(Command::Undo, ScrollAfter::Reveal),
            'y' => self.apply_silently(Command::Redo, ScrollAfter::Reveal),
            'a' => self.apply_silently(Command::SelectAll, ScrollAfter::Stay),
            'c' | 'x' | 'v' => self.exchange(letter),
            'o' if !repeat => self.project(crate::project::welcome::Project::Choose),
            'f' if shift => self.ask(PromptKind::Grep),
            'f' => self.ask(PromptKind::Find),
            'r' if shift => self.ask_replace(PromptKind::Grep),
            'r' => self.ask_replace(PromptKind::Find),
            // Ctrl+P - подсказка параметров, как в IDEA.
            'p' => self.ask_signature(crate::lang::signature::Call::Invoked),
            'l' if CHATS && shift => {
                if self.parts.files.has_project() {
                    self.claude(crate::chat::chats::Claude::List);
                }
            }
            'l' if CHATS => self.ask_chat(),
            'n' if shift => self.ask(PromptKind::File),
            'b' if shift => self.ask(PromptKind::Branch),
            'g' if shift => self.ask(PromptKind::Checkout),
            'b' if repeat || self.parts.busy.opening() => {}
            'b' if pressed.mods.has(Mods::ALT) => self.define(Places::Implementation, None),
            'b' => self.follow_link(),
            // В окне просмотра сочетание возвращает список изменённых файлов.
            'm' if shift && self.parts.review.base().is_some() => {
                self.git(crate::vcs::Git::Review { list: true })
            }
            'm' if shift => self.ask(PromptKind::Review),
            // Удержание клавиши не закрывает вкладку за вкладкой и не подтверждает
            // предупреждение.
            'w' if shift && !repeat => self.send(PanesMsg::Close(Closing::Pane)),
            'w' if !repeat => self.send(PanesMsg::Close(Closing::Active)),
            _ => {}
        }
    }

    /// Почему сочетание правки сейчас не правит текст: при экране настроек и панели файлов с
    /// клавишами оно правило бы вслепую, пока открывается файл - прежний, а вопрос о файле,
    /// просмотр и стенограмма текста не правят (выделить и скопировать в них можно, о вставке
    /// и вырезании говорит `exchange`).
    pub(crate) fn refusal(&self, letter: char) -> Option<&'static str> {
        match () {
            _ if self.parts.chrome.setup_shown() => Some(UNDER_SETUP),
            _ if self.parts.panes.browsing() => Some(BROWSING),
            _ if self.parts.busy.opening() => Some(OPENING),
            _ if self.parts.panes.is_empty() => None,
            _ if matches!(letter, 'z' | 'y' | 'd') && !self.editable() => Some(NOT_EDITABLE),
            _ => None,
        }
    }
}

impl App {
    /// Ctrl+C, Ctrl+X и Ctrl+V.
    pub(crate) fn exchange(&mut self, letter: char) {
        let (true, Some(editor)) = (
            self.parts.board.ready(),
            self.parts.texts.at(self.parts.panes.shown()),
        ) else {
            return;
        };
        match exchange(letter, self.parts.board.busy(), editor.has_selection()) {
            Exchange::Paste if !self.editable() => {
                self.show_notice(t(Text::PasteNotEditable).into());
            }
            Exchange::Paste => {
                self.parts
                    .board
                    .ask_paste(PasteTarget::Editor(place(editor)));
            }
            Exchange::Copy { cut: true } if !self.editable() => {
                self.show_notice(t(Text::CutNotEditable).into());
            }
            Exchange::Copy { cut } => {
                if let Some(text) = editor.selected_text() {
                    self.parts.board.copy_selected(text);
                }
                // Курсоры без выделения ничего не стирают.
                if cut {
                    self.apply_silently(Command::Insert(String::new()), ScrollAfter::Reveal);
                }
            }
            Exchange::Line { cut: true } if !self.editable() => {
                self.show_notice(t(Text::CutNotEditable).into());
            }
            Exchange::Line { cut } => {
                self.copy_line(editor.line_text(), cut);
            }
            Exchange::Busy => self.show_notice(CLIPBOARD_BUSY.into()),
        }
    }

    /// Строки курсоров `text` - в буфер обмена строчной копией; при `cut` они удаляются, иначе
    /// строка единственного курсора выделяется.
    pub(crate) fn copy_line(&mut self, text: String, cut: bool) {
        self.parts.board.copy_lines(text);
        match (cut, self.parts.texts.at(self.parts.panes.shown())) {
            (true, _) => self.apply_silently(Command::CutLine, ScrollAfter::Reveal),
            (false, Some(editor)) if editor.caret_count() == 1 => {
                self.select_line(editor.cursor().line)
            }
            (false, Some(_)) => {}
            (false, None) => {}
        }
    }

    /// Ответ на запрос вставки. Текст вставляется, только если с момента запроса не изменились
    /// ни текст, ни курсор, ни выделение: иначе он лёг бы не туда, куда его просили.
    pub(crate) fn pasted(&mut self, pasted: Result<Option<String>, String>) {
        let asked = match self.parts.board.answered() {
            // Вставку просила строка ввода: в неё идёт первая строка текста, если она ещё
            // открыта.
            Some(PasteTarget::Prompt(id)) => {
                if let Ok(Some(text)) = &pasted
                    && self.parts.prompt.paste_typed(id, text)
                {
                    self.refresh();
                }
                return;
            }
            Some(PasteTarget::Keys) => return self.keys_pasted(pasted.ok().flatten()),
            Some(PasteTarget::Editor(place)) => place,
            // Ответ, которого никто не ждёт.
            None => return,
        };
        let now = self.parts.texts.at(self.parts.panes.shown()).map(place);
        match pasted {
            // Пока клавиши у панели файлов или строки ввода, текст не правится: вставка легла бы
            // вслепую, а найденные вхождения устарели бы.
            Ok(Some(text))
                if Some(&asked) == now.as_ref()
                    && !self.parts.panes.browsing()
                    && !(self.parts.prompt.typing()
                        && !(self.parts.search).peeking(self.parts.prompt.grepping())) =>
            {
                let command = match asked.3 {
                    None if self.parts.board.is_line_copy(&text) => Command::InsertLine(text),
                    _ => Command::Insert(text),
                };
                self.apply_silently(command, ScrollAfter::Reveal);
            }
            Ok(Some(_)) => self.show_notice(PASTE_DROPPED.into()),
            Ok(None) => {}
            Err(error) => self.fail(Phrase::Clipboard(&error).to_string()),
        }
    }
}

impl App {
    /// Нажатие `pressed` для нескольких курсоров в показанном тексте; `true` - клавиша
    /// взята. J - по месту клавиши: сочетание не зависит от раскладки.
    pub(crate) fn caret_key(&mut self, pressed: &Pressed) -> bool {
        let busy = self.parts.chrome.setup_shown()
            || crate::project::welcome::is_welcome(&self.parts.files, &self.parts.panes)
            || self.parts.busy.opening()
            || self.parts.panes.browsing()
            || self.parts.prompt.listing();
        let Some(editor) = self
            .parts
            .texts
            .at(self.parts.panes.shown())
            .filter(|_| !busy)
        else {
            return false;
        };
        let (ctrl, alt, shift) = (
            pressed.mods.has(Mods::CTRL),
            pressed.mods.has(Mods::ALT),
            pressed.mods.has(Mods::SHIFT),
        );
        let j = alt && pressed.physical == PhysicalKey::Code(KeyCode::KeyJ);
        let command = match &pressed.logical {
            _ if j && ctrl && shift => Command::SelectEvery,
            _ if j && !ctrl && shift => Command::DropLast,
            _ if j && !ctrl => Command::SelectNext,
            Key::Named(NamedKey::ArrowUp) if ctrl && alt => Command::CaretLine(-1),
            Key::Named(NamedKey::ArrowDown) if ctrl && alt => Command::CaretLine(1),
            Key::Named(NamedKey::Escape) if editor.caret_count() > 1 => Command::SingleCaret,
            _ => return false,
        };
        self.apply_silently(command, ScrollAfter::Reveal);

        true
    }
}
