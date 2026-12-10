//! Маршрутизация клавиш: кому нажатие, сочетания редактора, буфер обмена, курсоры.

use pepe_core::{Command, Motion};
use winit::{
    event::KeyEvent,
    event_loop::ActiveEventLoop,
    keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
};

use crate::{
    app::{App, PasteTarget},
    editor::{
        commands::ScrollAfter,
        keys::{
            BROWSING, CHATS, KeyOwner, Keys, NOT_EDITABLE, OPENING, UNDER_SETUP,
            clipboard::{CLIPBOARD_BUSY, Exchange, PASTE_DROPPED, exchange, place},
            route, shortcut,
        },
    },
    lsp::language_servers::Places,
    search::prompt::PromptKind,
    text::{Phrase, Text, t},
};

impl App {
    /// Движение курсора с клавиатуры; с Shift тянет выделение.
    pub(crate) fn press(&mut self, motion: Motion) {
        let select = self.mouse.modifiers().shift_key();
        self.apply_silently(Command::Move { motion, select }, ScrollAfter::Reveal);
    }

    /// Страница вниз (`sign` 1) или вверх (-1): курсор и область просмотра вместе.
    pub(crate) fn turn_page(&mut self, sign: isize) {
        if let Some(page) = self.page_rows() {
            let lines = sign * page as isize;
            let select = self.mouse.modifiers().shift_key();
            let motion = Motion::Lines(lines);
            self.apply_silently(
                Command::Move { motion, select },
                ScrollAfter::Glide(lines as f64),
            );
        }
    }

    pub(crate) fn key(&mut self, event: KeyEvent, event_loop: &ActiveEventLoop) {
        if self.keys_key(&event) {
            return;
        }
        // Escape отменяет протяжку вкладки.
        if self.tabs.tab_drag().is_some() && event.logical_key == Key::Named(NamedKey::Escape) {
            return self.cancel_tab_drag();
        }
        if event.logical_key == Key::Named(NamedKey::Escape) && self.cancel_tree_drag() {
            return;
        }
        self.mouse.forget_clicks();
        self.lang.hide_problem_tip();
        self.hide_info();
        let (ctrl, shift) = (
            self.mouse.modifiers().control_key(),
            self.mouse.modifiers().shift_key(),
        );
        let plain =
            !ctrl && !self.mouse.modifiers().alt_key() && !self.mouse.modifiers().super_key();
        // Список дополнения забирает только свои клавиши; правка слова его сужает, остальные
        // клавиши его закрывают.
        let completing = self.chrome.menu().is_some_and(|menu| menu.completing());
        if completing && self.completion_key(&event.logical_key, plain) {
            return;
        }
        match self.route(&event.logical_key, event.physical_key) {
            KeyOwner::Menu => {
                let text = event.text.as_deref();

                return self.menu_key(&event.logical_key, text, (event.physical_key, event.repeat));
            }
            KeyOwner::Modal => return self.modal_key(&event.logical_key, event_loop),
            KeyOwner::Question => return self.question_key(&event.logical_key, event_loop),
            KeyOwner::Panel => return self.toggle_panel(),
            KeyOwner::Permit(allowed) => {
                // Автоповтор не отвечает на следующий запрос и не доходит до правки текста.
                if !event.repeat {
                    self.claude(crate::chat::chats::Claude::Permit(allowed));
                    self.redraw();
                }

                return;
            }
            KeyOwner::Dismiss => return self.dismiss(),
            KeyOwner::Prompt => return self.typed(&event),
            KeyOwner::Rest => {}
        }
        if self.caret_key(&event.logical_key, event.physical_key)
            || self.wrap_key(event.physical_key)
        {
            return;
        }
        if ctrl && event.physical_key == PhysicalKey::Code(KeyCode::Comma) {
            return self.setup_shortcut(shift);
        }
        if ctrl && let Some(letter) = shortcut(&event.logical_key, event.physical_key) {
            // Удержание клавиши не ставит запись в очередь повторно.
            if letter == 's' && !event.repeat && !self.tabs.is_empty() {
                // Предупреждение о закрытии вкладки гаснет: после отказа записи закрытие
                // начинается с него заново, а ошибка записи видна в строке статуса.
                self.notice = None;
                let next = self.guard.save(None);
                self.follow(next, event_loop);
            } else {
                self.ctrl_letter(letter, shift, event.repeat);
            }

            return;
        }
        // Ctrl+0 по месту клавиши - размер кода как у интерфейса.
        if ctrl && !shift && event.physical_key == PhysicalKey::Code(KeyCode::Digit0) {
            return self.zoom_code(None);
        }
        // Ctrl+1 и Ctrl+2 по месту клавиши: клавиши - левой или правой панели редактора.
        if ctrl && !shift {
            let right = match event.physical_key {
                PhysicalKey::Code(KeyCode::Digit1) => Some(false),
                PhysicalKey::Code(KeyCode::Digit2) => Some(true),
                _ => None,
            };
            if let Some(right) = right {
                return self.focus_pane(Some(right));
            }
        }
        if ctrl && event.logical_key == Key::Named(NamedKey::Tab) {
            return self.cycle(if shift { -1 } else { 1 });
        }
        if self.chrome.setup_shown() {
            return self.setup_key(&event.logical_key);
        }
        if crate::project::welcome::is_welcome(&self.files, &self.tabs) {
            return self.welcome_key(event.logical_key.clone(), event.repeat);
        }
        // Файл открывается: клавиша, набранная до его показа, правила бы прежний.
        if self.busy.opening() {
            return self.show_notice(OPENING.into());
        }
        if self.files.browsing() {
            return self.browse(&event.logical_key, event.repeat);
        }
        // Escape из редактора тоже возвращает дерево на место списка в панели.
        if self.find.listing() && event.logical_key == Key::Named(NamedKey::Escape) {
            return self.close_listing();
        }
        // Картинка: `+`, `-`, `0` - масштаб.
        if let Some(text) = &event.text
            && self.zoom_key(text)
        {
            return;
        }
        if self.archive_key(&event.logical_key, event.repeat)
            || self.pdf_key(&event.logical_key)
            || self.find_key(&event.logical_key)
        {
            return;
        }
        match event.logical_key {
            // Использования того, что под курсором: Alt+F7 и Shift+F12.
            Key::Named(NamedKey::F7) if self.mouse.modifiers().alt_key() && !event.repeat => {
                self.define(Places::References, None)
            }
            Key::Named(NamedKey::F12) if shift && !event.repeat => {
                self.define(Places::References, None)
            }
            // F7 без Alt - следующее изменённое место файла, с Shift - предыдущее.
            Key::Named(NamedKey::F7) => self.jump_to_change(if shift { -1 } else { 1 }),
            // Alt+Shift+стрелка - вкладка в левую или правую панель.
            Key::Named(key @ (NamedKey::ArrowLeft | NamedKey::ArrowRight))
                if shift && self.mouse.modifiers().alt_key() =>
            {
                self.move_tab_to_other_pane(self.tabs.active(), Some(key == NamedKey::ArrowRight));
            }
            Key::Named(NamedKey::ArrowLeft) if self.mouse.modifiers().alt_key() => {
                self.go_back_or_forward(true)
            }
            Key::Named(NamedKey::ArrowRight) if self.mouse.modifiers().alt_key() => {
                self.go_back_or_forward(false)
            }
            Key::Named(NamedKey::ArrowLeft) if ctrl => self.press(Motion::WordLeft),
            Key::Named(NamedKey::ArrowRight) if ctrl => self.press(Motion::WordRight),
            Key::Named(NamedKey::Home) if ctrl => self.press(Motion::FileStart),
            Key::Named(NamedKey::End) if ctrl => self.press(Motion::FileEnd),
            Key::Named(NamedKey::Escape) => self.hide_signature(),
            // Пока видна подсказка с перегрузками, стрелки вверх и вниз выбирают перегрузку.
            Key::Named(NamedKey::ArrowUp) if self.overloads_shown() => self.turn_signature(-1),
            Key::Named(NamedKey::ArrowDown) if self.overloads_shown() => self.turn_signature(1),
            Key::Named(NamedKey::ArrowLeft) => self.press(Motion::Left),
            Key::Named(NamedKey::ArrowRight) => self.press(Motion::Right),
            Key::Named(NamedKey::ArrowUp) => self.press(Motion::Lines(-1)),
            Key::Named(NamedKey::ArrowDown) => self.press(Motion::Lines(1)),
            Key::Named(NamedKey::Home) => self.press(Motion::LineStart),
            Key::Named(NamedKey::End) => self.press(Motion::LineEnd),
            Key::Named(NamedKey::PageUp) => self.turn_page(-1),
            Key::Named(NamedKey::PageDown) => self.turn_page(1),
            // Alt+Enter - быстрые исправления сервера у курсора.
            Key::Named(NamedKey::Enter) if self.mouse.modifiers().alt_key() => self.offer_fixes(),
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
                if let Some(text) = event.text
                    && plain
                    && !text.chars().any(char::is_control)
                    && self.apply(Command::Type(text.as_str().into()), ScrollAfter::Reveal)
                {
                    self.complete(Some(&text));
                    self.signature_typed(&text);
                }
            }
        }
    }

    /// Кто забирает клавишу `key` на месте `place` при нынешнем состоянии.
    pub(crate) fn route(&self, key: &Key, place: PhysicalKey) -> KeyOwner {
        route(Keys {
            modal: self.chrome.modal_shown(),
            menu: self.chrome.menu().is_some_and(|menu| !menu.completing()),
            asking: self.question().is_some(),
            ctrl: self.mouse.modifiers().control_key(),
            // Место клавиши, а не её символ: сочетание не зависит от раскладки.
            panel: self.mouse.modifiers().alt_key() && place == PhysicalKey::Code(KeyCode::Digit1),
            key,
            permits: self.talk.permit().is_some(),
            peeking: self.find.peeking(),
            prompt: self.find.typing(),
        })
    }

    /// Сочетание Ctrl с буквой `letter`, кроме записи по Ctrl+S.
    pub(crate) fn ctrl_letter(&mut self, letter: char, shift: bool, repeat: bool) {
        match letter {
            // Предпросмотр Markdown справа от текста включается и выключается.
            'v' if shift => {
                self.viewers.toggle_preview();
                self.ask_preview();
                self.redraw();
            }
            // Колонка авторов - вид, а не правка: переключается и из панели файлов.
            'a' if self.mouse.modifiers().alt_key() => self.git(crate::vcs::Git::ToggleBlame),
            'a' if self.files.browsing() && !self.find.listing() => {
                self.files.mark_all();
                self.redraw();
            }
            'c' | 'x' if self.files.browsing() && !shift && !self.find.listing() => {
                self.clip_files(letter == 'x');
            }
            'v' if self.files.browsing() && !shift && !self.find.listing() => self.paste_files(),
            'z' | 'y' if self.files.browsing() && !self.find.listing() => {
                self.undo_files(letter == 'z' && !shift);
            }
            'c' if !shift && self.preview_copy() => {}
            'z' | 'y' | 'a' | 'x' | 'v' | 'd' if let Some(refusal) = self.refusal(letter) => {
                self.show_notice(refusal.into());
            }
            // Закрытие вкладки, переход, поиск в файле и копирование - о тексте, скрытом экраном
            // настроек.
            'w' | 'b' | 'f' | 'r' | 'c' if !shift && self.chrome.setup_shown() => {}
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
                if self.files.has_project() {
                    self.claude(crate::chat::chats::Claude::List);
                }
            }
            'l' if CHATS => self.ask_chat(),
            'n' if shift => self.ask(PromptKind::File),
            'b' if shift => self.ask(PromptKind::Branch),
            'g' if shift => self.ask(PromptKind::Checkout),
            'b' if repeat || self.busy.opening() => {}
            'b' if self.mouse.modifiers().alt_key() => self.define(Places::Implementation, None),
            'b' => self.follow_link(),
            // В окне просмотра сочетание возвращает список изменённых файлов.
            'm' if shift && self.review.base().is_some() => {
                self.git(crate::vcs::Git::Review { list: true })
            }
            'm' if shift => self.ask(PromptKind::Review),
            // Удержание клавиши не закрывает вкладку за вкладкой и не подтверждает
            // предупреждение.
            'w' if shift && !repeat => {
                let own = self.tabs.panes().own(self.tabs.active(), self.tabs.len());
                self.close_tabs(|index| own.contains(&index));
            }
            'w' if !repeat => self.close(self.tabs.active()),
            _ => {}
        }
    }

    /// Почему сочетание правки сейчас не правит текст: при экране настроек и панели файлов с
    /// клавишами оно правило бы вслепую, пока открывается файл - прежний, а вопрос о файле,
    /// просмотр и стенограмма текста не правят (выделить и скопировать в них можно, о вставке
    /// и вырезании говорит `exchange`).
    pub(crate) fn refusal(&self, letter: char) -> Option<&'static str> {
        match () {
            _ if self.chrome.setup_shown() => Some(UNDER_SETUP),
            _ if self.files.browsing() => Some(BROWSING),
            _ if self.busy.opening() => Some(OPENING),
            _ if self.tabs.is_empty() => None,
            _ if matches!(letter, 'z' | 'y' | 'd') && !self.editable() => Some(NOT_EDITABLE),
            _ => None,
        }
    }
}

impl App {
    /// Ctrl+C, Ctrl+X и Ctrl+V.
    pub(crate) fn exchange(&mut self, letter: char) {
        let (Some(clipboard), Some(editor)) = (&self.clipboard, self.tabs.shown()) else {
            return;
        };
        match exchange(letter, self.pasting.is_some(), editor.has_selection()) {
            Exchange::Paste if !self.editable() => {
                self.show_notice(t(Text::PasteNotEditable).into());
            }
            Exchange::Paste => {
                self.pasting = Some(PasteTarget::Editor(place(editor)));
                clipboard.paste();
            }
            Exchange::Copy { cut: true } if !self.editable() => {
                self.show_notice(t(Text::CutNotEditable).into());
            }
            Exchange::Copy { cut } => {
                if let Some(text) = editor.selected_text() {
                    clipboard.copy(text);
                    self.line_copy = None;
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
                let text = editor.line_text();
                clipboard.copy(text.clone());
                self.copy_line(text, cut);
            }
            Exchange::Busy => self.show_notice(CLIPBOARD_BUSY.into()),
        }
    }

    /// Строки курсоров `text` уже в буфере обмена: они помечаются строчной копией и при `cut`
    /// удаляются, иначе строка единственного курсора выделяется.
    pub(crate) fn copy_line(&mut self, text: String, cut: bool) {
        self.line_copy = Some(text);
        match (cut, self.tabs.shown()) {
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
        let asked = match self.pasting.take() {
            // Вставку просила строка ввода: в неё идёт первая строка текста, если она ещё
            // открыта.
            Some(PasteTarget::Prompt(id)) => {
                if let (Some(prompt), Ok(Some(text))) = (self.find.prompt_mut(), &pasted)
                    && prompt.id == id
                {
                    prompt
                        .typing()
                        .insert(text.lines().next().unwrap_or_default().trim());
                    self.refresh();
                }
                return;
            }
            Some(PasteTarget::Keys) => {
                if let Ok(Some(text)) = &pasted {
                    self.keys_pasted(text);
                }
                return;
            }
            Some(PasteTarget::Editor(place)) => place,
            // Ответ, которого никто не ждёт.
            None => return,
        };
        let now = self.tabs.shown().map(place);
        match pasted {
            // Пока клавиши у панели файлов или строки ввода, текст не правится: вставка легла бы
            // вслепую, а найденные вхождения устарели бы.
            Ok(Some(text))
                if Some(&asked) == now.as_ref()
                    && !self.files.browsing()
                    && !self.find.typing() =>
            {
                let command = match asked.3 {
                    None if self.line_copy.as_ref() == Some(&text) => Command::InsertLine(text),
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
    /// Клавиша `key` на месте `place` для нескольких курсоров в показанном тексте; `true` -
    /// клавиша взята. J - по месту клавиши: сочетание не зависит от раскладки.
    pub(crate) fn caret_key(&mut self, key: &Key, place: PhysicalKey) -> bool {
        let busy = self.chrome.setup_shown()
            || crate::project::welcome::is_welcome(&self.files, &self.tabs)
            || self.busy.opening()
            || self.files.browsing()
            || self.find.listing();
        let Some(editor) = self.tabs.shown().filter(|_| !busy) else {
            return false;
        };
        let modifiers = self.mouse.modifiers();
        let (ctrl, alt, shift) = (
            modifiers.control_key(),
            modifiers.alt_key(),
            modifiers.shift_key(),
        );
        let j = alt && place == PhysicalKey::Code(KeyCode::KeyJ);
        let command = match key {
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
