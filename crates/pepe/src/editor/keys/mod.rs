//! Клавиатура: сочетания, ввод текста, буфер обмена по Ctrl+C/X/V.

use pepe_core::{Command, Motion};
use winit::{
    event::KeyEvent,
    event_loop::ActiveEventLoop,
    keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
};

use crate::text::{Text, t};
use crate::{
    app::App, editor::commands::ScrollAfter, lsp::language_servers::Places,
    search::prompt::PromptKind,
};

mod carets;
mod clipboard;

pub(crate) use clipboard::{CLIPBOARD_BUSY, Exchange, exchange};

/// Чаты Claude (Ctrl+L, Ctrl+Shift+L) на этапе 1 спрятаны: сочетания ничего не делают.
const CHATS: bool = false;
const UNDER_SETUP: &str = t(Text::EditInSettings);
const BROWSING: &str = t(Text::EditInFiles);
const OPENING: &str = t(Text::EditWhileOpening);
const NOT_EDITABLE: &str = t(Text::EditNotEditable);
/// Сдвиг в строках, который заведомо доводит список до края.
const TO_EDGE: f64 = 1e9;

/// Шаг клавиши в списке; знак - направление.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ListStep {
    Line(isize),
    Page(isize),
    Edge(isize),
}

/// Общая таблица шага всех списков: стрелки - строка, PgUp и PgDn - страница, Home и End -
/// край.
fn shift_of(key: &Key) -> Option<ListStep> {
    match key {
        Key::Named(NamedKey::ArrowUp) => Some(ListStep::Line(-1)),
        Key::Named(NamedKey::ArrowDown) => Some(ListStep::Line(1)),
        Key::Named(NamedKey::PageUp) => Some(ListStep::Page(-1)),
        Key::Named(NamedKey::PageDown) => Some(ListStep::Page(1)),
        Key::Named(NamedKey::Home) => Some(ListStep::Edge(-1)),
        Key::Named(NamedKey::End) => Some(ListStep::Edge(1)),
        _ => None,
    }
}

/// Строки прокрутки списка без выбора клавишей: `step` - на стрелку, `page` - на страницу,
/// Home и End - к краям. `None` - клавиша не листает.
pub(crate) fn scroll_lines(key: &Key, step: f64, page: f64) -> Option<f64> {
    shift_of(key).map(|shift| match shift {
        ListStep::Line(sign) => sign as f64 * step,
        ListStep::Page(sign) => sign as f64 * page,
        ListStep::Edge(sign) => sign as f64 * TO_EDGE,
    })
}

/// Выбор клавишей `key` в списке из `count` строк при `page` видимых, выбрана `picked`.
/// Стрелки и страницы упираются в края, а не идут по кругу; Home и End - к краям, если
/// `edges` (у списка под строкой ввода они остаются полю). Строки, для которых `skip`
/// истинно (заголовки групп), переступаются в сторону шага. `None` - клавиша не для
/// списка или он пуст.
pub(crate) fn pick(
    key: &Key,
    picked: usize,
    (count, page): (usize, usize),
    edges: bool,
    skip: impl Fn(usize) -> bool,
) -> Option<usize> {
    let shift = shift_of(key).filter(|shift| edges || !matches!(shift, ListStep::Edge(_)))?;
    let last = count.checked_sub(1)?;
    let (to, toward) = match shift {
        ListStep::Line(sign) => (picked.saturating_add_signed(sign), sign),
        ListStep::Page(sign) => (
            picked.saturating_add_signed(sign * page.max(1) as isize),
            sign,
        ),
        ListStep::Edge(sign) if sign < 0 => (0, 1),
        ListStep::Edge(_) => (last, -1),
    };

    Some(nearest_selectable(to.min(last), toward, last, skip))
}

/// Ближайшая к `at` строка списка до `last`, которую не нужно переступать: сначала в сторону
/// `toward`, у края - в обратную; все переступаются - `at`.
pub(crate) fn nearest_selectable(
    at: usize,
    toward: isize,
    last: usize,
    skip: impl Fn(usize) -> bool,
) -> usize {
    let free = |mut at: usize, toward: isize| loop {
        if !skip(at) {
            return Some(at);
        }
        at = at.checked_add_signed(toward).filter(|&next| next <= last)?;
    };

    free(at, toward).or_else(|| free(at, -toward)).unwrap_or(at)
}

impl App {
    /// Движение курсора с клавиатуры; с Shift тянет выделение.
    fn press(&mut self, motion: Motion) {
        let select = self.mouse.modifiers().shift_key();
        self.apply_silently(Command::Move { motion, select }, ScrollAfter::Reveal);
    }

    /// Страница вниз (`sign` 1) или вверх (-1): курсор и область просмотра вместе.
    fn turn_page(&mut self, sign: isize) {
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
        // Escape отменяет протяжку вкладки.
        if self.tabs.drag.is_some() && event.logical_key == Key::Named(NamedKey::Escape) {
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
            if letter == 's' && !event.repeat && !self.tabs.list.is_empty() {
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
                self.move_tab_to_other_pane(self.tabs.active, Some(key == NamedKey::ArrowRight));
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
    fn route(&self, key: &Key, place: PhysicalKey) -> KeyOwner {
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
    fn ctrl_letter(&mut self, letter: char, shift: bool, repeat: bool) {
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
                let own = self.tabs.panes.own(self.tabs.active, self.tabs.list.len());
                self.close_tabs(|index| own.contains(&index));
            }
            'w' if !repeat => self.close(self.tabs.active),
            _ => {}
        }
    }

    /// Почему сочетание правки сейчас не правит текст: при экране настроек и панели файлов с
    /// клавишами оно правило бы вслепую, пока открывается файл - прежний, а вопрос о файле,
    /// просмотр и стенограмма текста не правят (выделить и скопировать в них можно, о вставке
    /// и вырезании говорит `exchange`).
    fn refusal(&self, letter: char) -> Option<&'static str> {
        match () {
            _ if self.chrome.setup_shown() => Some(UNDER_SETUP),
            _ if self.files.browsing() => Some(BROWSING),
            _ if self.busy.opening() => Some(OPENING),
            _ if self.tabs.list.is_empty() => None,
            _ if matches!(letter, 'z' | 'y' | 'd') && !self.editable() => Some(NOT_EDITABLE),
            _ => None,
        }
    }
}

/// Буквы QWERTY по месту клавиши: сочетание с Ctrl работает в любой раскладке.
const LETTERS: [(KeyCode, char); 26] = [
    (KeyCode::KeyA, 'a'),
    (KeyCode::KeyB, 'b'),
    (KeyCode::KeyC, 'c'),
    (KeyCode::KeyD, 'd'),
    (KeyCode::KeyE, 'e'),
    (KeyCode::KeyF, 'f'),
    (KeyCode::KeyG, 'g'),
    (KeyCode::KeyH, 'h'),
    (KeyCode::KeyI, 'i'),
    (KeyCode::KeyJ, 'j'),
    (KeyCode::KeyK, 'k'),
    (KeyCode::KeyL, 'l'),
    (KeyCode::KeyM, 'm'),
    (KeyCode::KeyN, 'n'),
    (KeyCode::KeyO, 'o'),
    (KeyCode::KeyP, 'p'),
    (KeyCode::KeyQ, 'q'),
    (KeyCode::KeyR, 'r'),
    (KeyCode::KeyS, 's'),
    (KeyCode::KeyT, 't'),
    (KeyCode::KeyU, 'u'),
    (KeyCode::KeyV, 'v'),
    (KeyCode::KeyW, 'w'),
    (KeyCode::KeyX, 'x'),
    (KeyCode::KeyY, 'y'),
    (KeyCode::KeyZ, 'z'),
];

/// Буква сочетания с Ctrl: латинская буква раскладки, а если клавиша даёт букву другого
/// алфавита - буква, стоящая на этой клавише в QWERTY.
pub(crate) fn shortcut(logical: &Key, physical: PhysicalKey) -> Option<char> {
    let Key::Character(text) = logical else {
        return None;
    };
    let mut letters = text.chars();
    match (letters.next()?, letters.next(), physical) {
        (letter, None, _) if letter.is_ascii_alphabetic() => Some(letter.to_ascii_lowercase()),
        (letter, None, PhysicalKey::Code(code)) if letter.is_alphabetic() => LETTERS
            .iter()
            .find(|(place, _)| *place == code)
            .map(|(_, letter)| *letter),
        _ => None,
    }
}

/// Что известно о нажатой клавише и о том, что сейчас ждёт клавиш.
#[derive(Clone, Copy)]
struct Keys<'a> {
    /// Показано модальное окошко окна.
    modal: bool,
    menu: bool,
    /// Показан вопрос о файле показанной вкладки.
    asking: bool,
    ctrl: bool,
    /// Alt+1 по месту клавиши.
    panel: bool,
    key: &'a Key,
    /// Есть запросы разрешений от чатов.
    permits: bool,
    /// Открыт предпросмотр поиска по проекту с редактором.
    peeking: bool,
    /// Клавиши у открытой строки ввода (`Finder::typing`).
    prompt: bool,
}

/// Кто забирает клавишу.
#[derive(Debug, PartialEq)]
enum KeyOwner {
    Modal,
    Menu,
    Question,
    Panel,
    /// Ответ на запрос разрешения Claude: Ctrl+Enter - разрешить, Ctrl+Delete - отказать.
    Permit(bool),
    /// Esc у предпросмотра поиска по проекту закрывает окошко.
    Dismiss,
    Prompt,
    /// Сочетания и редактор.
    Rest,
}

/// Порядок перехвата клавиши: модальное окошко (забирает все клавиши), открытый список, вопрос о файле (сочетания с Ctrl идут мимо
/// него, а правку под вопросом не пускает `editable`), панель файлов, ответ на запрос разрешения,
/// предпросмотр поиска, строка ввода; остальное - сочетаниям и редактору.
fn route(keys: Keys) -> KeyOwner {
    let answer = match keys.key {
        Key::Named(NamedKey::Enter) => Some(true),
        Key::Named(NamedKey::Delete) => Some(false),
        _ => None,
    };

    match answer.filter(|_| keys.ctrl && keys.permits) {
        _ if keys.modal => KeyOwner::Modal,
        _ if keys.menu => KeyOwner::Menu,
        _ if keys.asking && !keys.ctrl => KeyOwner::Question,
        _ if keys.panel => KeyOwner::Panel,
        Some(allowed) => KeyOwner::Permit(allowed),
        None if keys.peeking && *keys.key == Key::Named(NamedKey::Escape) => KeyOwner::Dismiss,
        None if keys.prompt => KeyOwner::Prompt,
        None => KeyOwner::Rest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{text, with_tab};

    /// Ждёт ответа на поиск в файле и отдаёт его приложению.
    fn found(app: &mut App, events: &std::sync::mpsc::Receiver<crate::app::Event>) {
        use crate::app::{Event, SearchEvent};
        loop {
            let event = events.recv_timeout(std::time::Duration::from_secs(20));
            if let Event::Search(SearchEvent::Found(id, revision, found)) = event.unwrap() {
                return app.found(id, revision, found);
            }
        }
    }

    #[test]
    fn keys_go_to_the_text_under_an_open_search_and_ctrl_f_returns_them() {
        use winit::keyboard::ModifiersState;
        let (mut app, events) = with_tab("find.txt", "foo\nbar\nfoo\n");
        let (clipboard, copied) = crate::infra::clipboard::Clipboard::headless();
        app.clipboard = Some(clipboard);
        app.ask(PromptKind::Find);
        app.find.prompt_mut().unwrap().field.set("foo".into());
        app.refresh();
        found(&mut app, &events);
        let at = |line, column| pepe_core::Cursor { line, column };
        let place = |app: &mut App, cursor| {
            let select = false;
            app.apply_silently(Command::Place { cursor, select }, ScrollAfter::Stay);
        };
        let x = Key::Character("x".into());
        let x_place = PhysicalKey::Code(KeyCode::KeyX);
        app.mouse.modifiers_changed(ModifiersState::CONTROL);
        assert_eq!(app.route(&x, x_place), KeyOwner::Prompt);
        // Щелчок в текст: клавиши у редактора, строка поиска открыта.
        app.find_keys(true);
        assert_eq!(app.route(&x, x_place), KeyOwner::Rest);
        place(&mut app, at(1, 0));
        app.ctrl_letter('x', false, false);
        assert_eq!(text(&app), "foo\nfoo\n");
        assert!(matches!(
            copied.try_recv(),
            Ok(crate::infra::clipboard::Request::Copy(_))
        ));
        // Подсветка идёт за правкой, курсор остаётся на месте.
        found(&mut app, &events);
        assert_eq!(*app.find.found(), [(0, 0, 3), (1, 0, 3)]);
        assert_eq!(app.tabs[0].cursor(), at(1, 0));
        app.mouse.modifiers_changed(ModifiersState::empty());
        let z = Key::Character("z".into());
        assert_eq!(
            app.route(&z, PhysicalKey::Code(KeyCode::KeyZ)),
            KeyOwner::Rest
        );
        app.apply_silently(Command::Type("z".into()), ScrollAfter::Reveal);
        assert_eq!(text(&app), "foo\nzfoo\n");
        assert!(app.find.asking(&[PromptKind::Find]));
        found(&mut app, &events);
        assert_eq!(*app.find.found(), [(0, 0, 3), (1, 1, 4)]);
        // F3 из текста - к следующему найденному.
        place(&mut app, at(0, 0));
        assert!(app.find_key(&Key::Named(NamedKey::F3)));
        assert_eq!(app.tabs[0].selection(), Some((at(1, 1), at(1, 4))));
        // Ctrl+F возвращает клавиши в поле, выделенное - в поиск.
        place(&mut app, at(1, 0));
        app.apply_silently(Command::SelectWord(at(1, 0)), ScrollAfter::Stay);
        app.ctrl_letter('f', false, false);
        assert_eq!(
            app.route(&z, PhysicalKey::Code(KeyCode::KeyZ)),
            KeyOwner::Prompt
        );
        assert_eq!(app.find.prompt().unwrap().field.text, "zfoo");
        // Esc из текста закрывает строку поиска.
        app.find_keys(true);
        assert!(app.find_key(&Key::Named(NamedKey::Escape)));
        assert!(app.find.prompt().is_none());
    }

    #[test]
    fn list_keys_stop_at_the_edges_page_and_step_over_skipped_rows() {
        let named = |key| Key::Named(key);
        let none = |_| false;
        let (up, down) = (named(NamedKey::ArrowUp), named(NamedKey::ArrowDown));
        let (home, end) = (named(NamedKey::Home), named(NamedKey::End));
        assert_eq!(pick(&down, 9, (10, 4), true, none), Some(9));
        assert_eq!(pick(&up, 0, (10, 4), true, none), Some(0));
        assert_eq!(
            pick(&named(NamedKey::PageDown), 3, (10, 4), true, none),
            Some(7)
        );
        assert_eq!(
            pick(&named(NamedKey::PageDown), 7, (10, 4), true, none),
            Some(9)
        );
        assert_eq!(
            pick(&named(NamedKey::PageUp), 2, (10, 4), true, none),
            Some(0)
        );
        assert_eq!(pick(&end, 2, (10, 4), true, none), Some(9));
        assert_eq!(pick(&home, 5, (10, 4), true, none), Some(0));
        // У списка под строкой ввода Home и End остаются полю; пустой список клавиш не берёт.
        assert_eq!(pick(&home, 5, (10, 4), false, none), None);
        assert_eq!(pick(&down, 0, (0, 4), true, none), None);
        assert_eq!(pick(&named(NamedKey::Enter), 0, (10, 4), true, none), None);
        // Заголовки 0 и 4 переступаются в сторону шага, у края - обратно.
        let title = |row| row == 0 || row == 4;
        assert_eq!(pick(&down, 3, (10, 4), true, title), Some(5));
        assert_eq!(pick(&up, 5, (10, 4), true, title), Some(3));
        assert_eq!(pick(&up, 1, (10, 4), true, title), Some(1));
        assert_eq!(pick(&home, 7, (10, 4), true, title), Some(1));
        assert_eq!(nearest_selectable(0, 1, 9, title), 1);
        assert_eq!(scroll_lines(&end, 1.0, 5.0), Some(TO_EDGE));
        assert_eq!(scroll_lines(&named(NamedKey::PageUp), 1.0, 5.0), Some(-5.0));
    }

    #[test]
    fn hidden_tab_is_not_edited_under_setup() {
        let (mut app, _events) = with_tab("setup.txt", "abc");
        assert!(app.apply(Command::Type("x".into()), ScrollAfter::Reveal));
        assert!(!app.apply(
            Command::Move {
                motion: Motion::Right,
                select: false
            },
            ScrollAfter::Reveal
        ));
        assert_eq!(text(&app), "xabc");
        assert!(app.editable());
        app.chrome.set_setup(Some((0, 0)));
        assert!(!app.editable());
        assert!(!app.apply(Command::Type("y".into()), ScrollAfter::Reveal));
        for letter in ['z', 'y', 'd', 'x', 'v', 'a'] {
            app.ctrl_letter(letter, false, false);
        }
        app.apply_silently(Command::Type("y".into()), ScrollAfter::Reveal);
        assert_eq!(text(&app), "xabc");
        assert_eq!(app.tabs.list.len(), 1);
        app.ctrl_letter('w', false, false);
        assert_eq!(app.tabs.list.len(), 1);
        app.chrome.set_setup(None);
        app.ctrl_letter('z', false, false);
        assert_eq!(text(&app), "abc");
    }

    #[test]
    fn ctrl_letters_edit_an_ordinary_php_tab() {
        let (mut app, _events) = with_tab("dup.php", "<?php\n$a = 1;\n");
        app.apply_silently(
            Command::Move {
                motion: Motion::Lines(1),
                select: false,
            },
            ScrollAfter::Reveal,
        );
        app.ctrl_letter('d', false, false);
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n");
        app.ctrl_letter('d', true, false);
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n$a = 1;\n");
        app.ctrl_letter('z', false, false);
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n");
        app.ctrl_letter('z', true, false);
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n$a = 1;\n");
        app.ctrl_letter('z', false, false);
        app.ctrl_letter('y', false, false);
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n$a = 1;\n");
        app.ctrl_letter('a', false, false);
        assert!(app.tabs.list[0].selection().is_some());
    }

    #[test]
    fn refused_ctrl_edit_says_why() {
        let (mut app, _events) = with_tab("refused.php", "<?php\n");
        app.focus(true);
        app.ctrl_letter('d', false, false);
        assert_eq!(text(&app), "<?php\n");
        assert_eq!(app.notice.as_deref(), Some(BROWSING));
        app.focus(false);
        app.begin(crate::chrome::status::BackgroundWork::Opening);
        app.ctrl_letter('d', true, false);
        assert_eq!(app.notice.as_deref(), Some(OPENING));
        assert_eq!(text(&app), "<?php\n");
        assert!(
            app.busy
                .finish(crate::chrome::status::BackgroundWork::Opening)
        );
        app.ctrl_letter('d', false, false);
        assert_eq!(text(&app), "<?php\n<?php\n");
    }

    #[test]
    fn key_goes_to_whoever_waits_for_it_first() {
        let (enter, escape, letter) = (
            Key::Named(NamedKey::Enter),
            Key::Named(NamedKey::Escape),
            Key::Character("a".into()),
        );
        let idle = Keys {
            modal: false,
            menu: false,
            asking: false,
            ctrl: false,
            panel: false,
            key: &letter,
            permits: false,
            peeking: false,
            prompt: false,
        };
        assert_eq!(route(Keys { ..idle }), KeyOwner::Rest);
        // Список забирает всё, даже при вопросе и строке ввода.
        let all = Keys {
            menu: true,
            asking: true,
            prompt: true,
            ..idle
        };
        assert_eq!(route(all), KeyOwner::Menu);
        // Окошко забирает всё, даже сочетания.
        let modal = Keys {
            modal: true,
            menu: true,
            ctrl: true,
            ..idle
        };
        assert_eq!(route(modal), KeyOwner::Modal);
        // Вопрос забирает клавиши без Ctrl, сочетания идут дальше.
        assert_eq!(
            route(Keys {
                asking: true,
                ..idle
            }),
            KeyOwner::Question
        );
        assert_eq!(
            route(Keys {
                asking: true,
                ctrl: true,
                ..idle
            }),
            KeyOwner::Rest
        );
        assert_eq!(
            route(Keys {
                asking: true,
                panel: true,
                ..idle
            }),
            KeyOwner::Question
        );
        // Ctrl+Enter отвечает на запрос разрешения, только если он есть.
        let answer = Keys {
            ctrl: true,
            key: &enter,
            permits: true,
            prompt: true,
            ..idle
        };
        assert_eq!(route(answer), KeyOwner::Permit(true));
        let typed = Keys {
            ctrl: true,
            key: &enter,
            prompt: true,
            ..idle
        };
        assert_eq!(route(typed), KeyOwner::Prompt);
        // У предпросмотра поиска Esc закрывает окошко, остальное правит текст: клавиши не
        // у строки ввода.
        let peek = Keys {
            peeking: true,
            ..idle
        };
        assert_eq!(
            route(Keys {
                key: &escape,
                ..peek
            }),
            KeyOwner::Dismiss
        );
        assert_eq!(route(peek), KeyOwner::Rest);
        assert_eq!(
            route(Keys {
                prompt: true,
                ..idle
            }),
            KeyOwner::Prompt
        );
    }

    #[test]
    fn shortcut_follows_latin_layouts_and_falls_back_to_the_key_place() {
        let key = |text: &str| Key::Character(text.into());
        let code = PhysicalKey::Code;

        assert_eq!(shortcut(&key("s"), code(KeyCode::KeyS)), Some('s'));
        assert_eq!(shortcut(&key("Z"), code(KeyCode::KeyZ)), Some('z'));
        // AZERTY: буква Z стоит на месте W.
        assert_eq!(shortcut(&key("z"), code(KeyCode::KeyW)), Some('z'));
        // Русская раскладка: Ы на месте S.
        assert_eq!(shortcut(&key("ы"), code(KeyCode::KeyS)), Some('s'));
        assert_eq!(shortcut(&key("щ"), code(KeyCode::KeyO)), Some('o'));
        // Вся русская раскладка: каждая буква - по месту своей клавиши.
        let russian = "фисвуапршолдьтщзйкыегмцчня";
        for ((place, letter), sign) in LETTERS.iter().zip(russian.chars()) {
            assert_eq!(
                shortcut(&key(&sign.to_string()), code(*place)),
                Some(*letter)
            );
        }
        assert_eq!(shortcut(&key("м"), code(KeyCode::KeyV)), Some('v'));
        // Dvorak: на месте Z стоит точка с запятой.
        assert_eq!(shortcut(&key(";"), code(KeyCode::KeyZ)), None);
        assert_eq!(
            shortcut(&Key::Named(NamedKey::Enter), code(KeyCode::Enter)),
            None
        );
    }
}
