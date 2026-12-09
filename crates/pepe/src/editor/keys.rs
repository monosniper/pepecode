//! Клавиатура: сочетания, ввод текста, буфер обмена по Ctrl+C/X/V.

use pepe_core::{Command, Editor, Motion};
use winit::{
    event::KeyEvent,
    event_loop::ActiveEventLoop,
    keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
};

use crate::{
    app::{App, Pasting, Place},
    editor::commands::Follow,
    lsp::language_servers::Places,
    search::prompt::Ask,
};

pub(crate) const CLIPBOARD_BUSY: &str = "буфер обмена ждёт ответа на прошлую вставку";
/// Чаты Claude (Ctrl+L, Ctrl+Shift+L) на этапе 1 спрятаны: сочетания ничего не делают.
const CHATS: bool = false;
const UNDER_SETUP: &str = "правка не сделана: открыты настройки, Esc - вернуться к тексту";
const BROWSING: &str = "правка не сделана: клавиши у панели файлов, Esc - вернуться к тексту";
const OPENING: &str = "правка не сделана: файл ещё открывается";
const NOT_EDITABLE: &str = "правка не сделана: текст этой вкладки сейчас не правится";
const PASTE_DROPPED: &str = "вставка отменена: текст или курсор изменились, пока она шла";
/// Сдвиг в строках, который заведомо доводит список до края.
const TO_EDGE: f64 = 1e9;

/// Шаг клавиши в списке; знак - направление.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shift {
    Line(isize),
    Page(isize),
    Edge(isize),
}

/// Общая таблица шага всех списков: стрелки - строка, PgUp и PgDn - страница, Home и End -
/// край.
fn shift_of(key: &Key) -> Option<Shift> {
    match key {
        Key::Named(NamedKey::ArrowUp) => Some(Shift::Line(-1)),
        Key::Named(NamedKey::ArrowDown) => Some(Shift::Line(1)),
        Key::Named(NamedKey::PageUp) => Some(Shift::Page(-1)),
        Key::Named(NamedKey::PageDown) => Some(Shift::Page(1)),
        Key::Named(NamedKey::Home) => Some(Shift::Edge(-1)),
        Key::Named(NamedKey::End) => Some(Shift::Edge(1)),
        _ => None,
    }
}

/// Строки прокрутки списка без выбора клавишей: `step` - на стрелку, `page` - на страницу,
/// Home и End - к краям. `None` - клавиша не листает.
pub(crate) fn scroll_lines(key: &Key, step: f64, page: f64) -> Option<f64> {
    shift_of(key).map(|shift| match shift {
        Shift::Line(sign) => sign as f64 * step,
        Shift::Page(sign) => sign as f64 * page,
        Shift::Edge(sign) => sign as f64 * TO_EDGE,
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
    let shift = shift_of(key).filter(|shift| edges || !matches!(shift, Shift::Edge(_)))?;
    let last = count.checked_sub(1)?;
    let (to, toward) = match shift {
        Shift::Line(sign) => (picked.saturating_add_signed(sign), sign),
        Shift::Page(sign) => (
            picked.saturating_add_signed(sign * page.max(1) as isize),
            sign,
        ),
        Shift::Edge(sign) if sign < 0 => (0, 1),
        Shift::Edge(_) => (last, -1),
    };

    Some(settle(to.min(last), toward, last, skip))
}

/// Ближайшая к `at` строка списка до `last`, которую не нужно переступать: сначала в сторону
/// `toward`, у края - в обратную; все переступаются - `at`.
pub(crate) fn settle(at: usize, toward: isize, last: usize, skip: impl Fn(usize) -> bool) -> usize {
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
        let select = self.mouse.modifiers.shift_key();
        self.apply_silently(Command::Move { motion, select }, Follow::Reveal);
    }

    /// Страница вниз (`sign` 1) или вверх (-1): курсор и область просмотра вместе.
    fn turn_page(&mut self, sign: isize) {
        if let Some(page) = self.page_rows() {
            let lines = sign * page as isize;
            let select = self.mouse.modifiers.shift_key();
            let motion = Motion::Lines(lines);
            self.apply_silently(
                Command::Move { motion, select },
                Follow::Glide(lines as f64),
            );
        }
    }

    pub(crate) fn key(&mut self, event: KeyEvent, event_loop: &ActiveEventLoop) {
        // Escape отменяет протяжку вкладки.
        if self.mouse.tab_drag.is_some() && event.logical_key == Key::Named(NamedKey::Escape) {
            return self.cancel_tab_drag();
        }
        if event.logical_key == Key::Named(NamedKey::Escape) && self.cancel_tree_drag() {
            return;
        }
        self.mouse.clicks.reset();
        self.problems.tip = None;
        self.hide_info();
        let (ctrl, shift) = (
            self.mouse.modifiers.control_key(),
            self.mouse.modifiers.shift_key(),
        );
        let plain = !ctrl && !self.mouse.modifiers.alt_key() && !self.mouse.modifiers.super_key();
        // Список дополнения забирает только свои клавиши; правка слова его сужает, остальные
        // клавиши его закрывают.
        let completing = self.menu.as_ref().is_some_and(|menu| menu.completing());
        if completing && self.completion_key(&event.logical_key, plain) {
            return;
        }
        let route = route(Keys {
            modal: self.modal.is_some(),
            menu: self.menu.as_ref().is_some_and(|menu| !menu.completing()),
            asking: self.question().is_some(),
            ctrl,
            // Место клавиши, а не её символ: сочетание не зависит от раскладки.
            panel: self.mouse.modifiers.alt_key()
                && event.physical_key == PhysicalKey::Code(KeyCode::Digit1),
            key: &event.logical_key,
            permits: !self.talk.permits.is_empty(),
            peeking: self.peeking(),
            prompt: self.find.prompt.is_some(),
        });
        match route {
            Route::Menu => {
                let text = event.text.as_deref();

                return self.menu_key(&event.logical_key, text, (event.physical_key, event.repeat));
            }
            Route::Modal => return self.modal_key(&event.logical_key, event_loop),
            Route::Question => return self.question_key(&event.logical_key, event_loop),
            Route::Panel => return self.toggle_panel(),
            Route::Permit(allowed) => {
                // Автоповтор не отвечает на следующий запрос и не доходит до правки текста.
                if !event.repeat {
                    self.permit(allowed);
                }

                return;
            }
            Route::Dismiss => return self.dismiss(),
            Route::Prompt => return self.typed(&event),
            Route::Rest => {}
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
                self.chord(letter, shift, event.repeat);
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
        if self.setup.shown.is_some() {
            return self.setup_key(&event.logical_key);
        }
        if self.is_welcome() {
            return self.greet(&event.logical_key, event.repeat);
        }
        // Файл открывается: клавиша, набранная до его показа, правила бы прежний.
        if self.opening() {
            return self.say(OPENING.into());
        }
        if self.browsing {
            return self.browse(&event.logical_key, event.repeat);
        }
        // Escape из редактора тоже возвращает дерево на место списка в панели.
        if self.find.listing && event.logical_key == Key::Named(NamedKey::Escape) {
            return self.close_listing();
        }
        // Картинка: `+`, `-`, `0` - масштаб.
        if let Some(text) = &event.text
            && self.zoom_key(text)
        {
            return;
        }
        if self.archive_key(&event.logical_key, event.repeat) || self.pdf_key(&event.logical_key) {
            return;
        }
        match event.logical_key {
            // Использования того, что под курсором: Alt+F7 и Shift+F12.
            Key::Named(NamedKey::F7) if self.mouse.modifiers.alt_key() && !event.repeat => {
                self.define(Places::References, None)
            }
            Key::Named(NamedKey::F12) if shift && !event.repeat => {
                self.define(Places::References, None)
            }
            // F7 без Alt - следующее изменённое место файла, с Shift - предыдущее.
            Key::Named(NamedKey::F7) => self.hop(if shift { -1 } else { 1 }),
            // Alt+Shift+стрелка - вкладка в левую или правую панель.
            Key::Named(key @ (NamedKey::ArrowLeft | NamedKey::ArrowRight))
                if shift && self.mouse.modifiers.alt_key() =>
            {
                self.carry(self.active, Some(key == NamedKey::ArrowRight));
            }
            Key::Named(NamedKey::ArrowLeft) if self.mouse.modifiers.alt_key() => self.travel(true),
            Key::Named(NamedKey::ArrowRight) if self.mouse.modifiers.alt_key() => {
                self.travel(false)
            }
            Key::Named(NamedKey::ArrowLeft) if ctrl => self.press(Motion::WordLeft),
            Key::Named(NamedKey::ArrowRight) if ctrl => self.press(Motion::WordRight),
            Key::Named(NamedKey::Home) if ctrl => self.press(Motion::FileStart),
            Key::Named(NamedKey::End) if ctrl => self.press(Motion::FileEnd),
            Key::Named(NamedKey::ArrowLeft) => self.press(Motion::Left),
            Key::Named(NamedKey::ArrowRight) => self.press(Motion::Right),
            Key::Named(NamedKey::ArrowUp) => self.press(Motion::Lines(-1)),
            Key::Named(NamedKey::ArrowDown) => self.press(Motion::Lines(1)),
            Key::Named(NamedKey::Home) => self.press(Motion::LineStart),
            Key::Named(NamedKey::End) => self.press(Motion::LineEnd),
            Key::Named(NamedKey::PageUp) => self.turn_page(-1),
            Key::Named(NamedKey::PageDown) => self.turn_page(1),
            Key::Named(NamedKey::Enter) => self.apply_silently(Command::NewLine, Follow::Reveal),
            // Shift+Tab ничего не вставляет.
            Key::Named(NamedKey::Tab) if shift => {}
            Key::Named(NamedKey::Tab) => self.apply_silently(Command::Indent, Follow::Reveal),
            Key::Named(NamedKey::Backspace) => {
                let motion = if ctrl { Motion::WordLeft } else { Motion::Left };
                // Открытый список дополнения сужается обратно по стёртому.
                if self.apply(Command::Delete(motion), Follow::Reveal) && completing {
                    self.complete(None);
                }
            }
            Key::Named(NamedKey::Delete) => {
                let motion = if ctrl {
                    Motion::WordRight
                } else {
                    Motion::Right
                };
                self.apply_silently(Command::Delete(motion), Follow::Reveal);
            }
            _ => {
                if let Some(text) = event.text
                    && plain
                    && !text.chars().any(char::is_control)
                    && self.apply(Command::Type(text.as_str().into()), Follow::Reveal)
                {
                    self.complete(Some(&text));
                }
            }
        }
    }

    /// Сочетание Ctrl с буквой `letter`, кроме записи по Ctrl+S.
    fn chord(&mut self, letter: char, shift: bool, repeat: bool) {
        match letter {
            // Предпросмотр Markdown справа от текста включается и выключается.
            'v' if shift => {
                self.preview_shown = !self.preview_shown;
                self.ask_preview();
                self.redraw();
            }
            // Колонка авторов - вид, а не правка: переключается и из панели файлов.
            'a' if self.mouse.modifiers.alt_key() => self.toggle_blame(),
            'a' if self.browsing && !self.find.listing => {
                self.tree.mark_all();
                self.redraw();
            }
            'c' | 'x' if self.browsing && !shift && !self.find.listing => {
                self.clip_files(letter == 'x');
            }
            'v' if self.browsing && !shift && !self.find.listing => self.paste_files(),
            'z' | 'y' if self.browsing && !self.find.listing => {
                self.undo_files(letter == 'z' && !shift);
            }
            'z' | 'y' | 'a' | 'x' | 'v' | 'd' if let Some(refusal) = self.refusal(letter) => {
                self.say(refusal.into());
            }
            // Закрытие вкладки, переход, поиск в файле и копирование - о тексте, скрытом экраном
            // настроек.
            'w' | 'b' | 'f' | 'c' if !shift && self.setup.shown.is_some() => {}
            'd' => self.apply_silently(Command::Duplicate, Follow::Reveal),
            'z' if shift => self.apply_silently(Command::Redo, Follow::Reveal),
            'z' => self.apply_silently(Command::Undo, Follow::Reveal),
            'y' => self.apply_silently(Command::Redo, Follow::Reveal),
            'a' => self.apply_silently(Command::SelectAll, Follow::Stay),
            'c' | 'x' | 'v' => self.exchange(letter),
            'o' if !repeat => self.choose(),
            'f' if shift => self.ask(Ask::Grep),
            'f' => self.ask(Ask::Find),
            // Ctrl+Shift+N - поиск файла по имени, как в IDEA; Ctrl+P - то же.
            'p' => self.ask(Ask::File),
            'l' if CHATS && shift => {
                if self.has_project() {
                    self.list_chats();
                }
            }
            'l' if CHATS => self.ask(Ask::Chat),
            'n' if shift => self.ask(Ask::File),
            'b' if shift => self.ask(Ask::Branch),
            'g' if shift => self.ask(Ask::Checkout),
            'b' if repeat || self.opening() => {}
            'b' if self.mouse.modifiers.alt_key() => self.define(Places::Implementation, None),
            'b' => self.follow_link(),
            // В окне просмотра сочетание возвращает список изменённых файлов.
            'm' if shift && self.review.base.is_some() => self.review(true),
            'm' if shift => self.ask(Ask::Review),
            // Удержание клавиши не закрывает вкладку за вкладкой и не подтверждает
            // предупреждение.
            'w' if shift && !repeat => {
                let own = self.panes.own(self.active, self.tabs.len());
                self.close_tabs(|index| own.contains(&index));
            }
            'w' if !repeat => self.close(self.active),
            _ => {}
        }
    }

    /// Почему сочетание правки сейчас не правит текст: при экране настроек и панели файлов с
    /// клавишами оно правило бы вслепую, пока открывается файл - прежний, а вопрос о файле,
    /// просмотр и стенограмма текста не правят (выделить и скопировать в них можно, о вставке
    /// и вырезании говорит `exchange`).
    fn refusal(&self, letter: char) -> Option<&'static str> {
        match () {
            _ if self.setup.shown.is_some() => Some(UNDER_SETUP),
            _ if self.browsing => Some(BROWSING),
            _ if self.opening() => Some(OPENING),
            _ if self.tabs.is_empty() => None,
            _ if matches!(letter, 'z' | 'y' | 'd') && !self.editable() => Some(NOT_EDITABLE),
            _ => None,
        }
    }

    /// Ctrl+C, Ctrl+X и Ctrl+V.
    pub(crate) fn exchange(&mut self, letter: char) {
        let (Some(clipboard), Some(editor)) = (&self.clipboard, self.shown_tab()) else {
            return;
        };
        match exchange(letter, self.pasting.is_some(), editor.selection().is_some()) {
            Exchange::Paste if !self.editable() => {
                self.say("вставить нельзя: текст этой вкладки сейчас не правится".into());
            }
            Exchange::Paste => {
                self.pasting = Some(Pasting::Editor(place(editor)));
                clipboard.paste();
            }
            Exchange::Copy { cut: true } if !self.editable() => {
                self.say("вырезать нельзя: текст этой вкладки сейчас не правится".into());
            }
            Exchange::Copy { cut } => {
                if let Some(text) = editor.selected_text() {
                    clipboard.copy(text);
                    self.line_copy = None;
                }
                if cut {
                    self.apply_silently(Command::Delete(Motion::Left), Follow::Reveal);
                }
            }
            Exchange::Line { cut: true } if !self.editable() => {
                self.say("вырезать нельзя: текст этой вкладки сейчас не правится".into());
            }
            Exchange::Line { cut } => {
                let text = editor.line_text();
                clipboard.copy(text.clone());
                self.copy_line(text, cut);
            }
            Exchange::Busy => self.say(CLIPBOARD_BUSY.into()),
        }
    }

    /// Строка курсора `text` уже в буфере обмена: она помечается строчной копией и при `cut`
    /// удаляется, иначе выделяется.
    fn copy_line(&mut self, text: String, cut: bool) {
        self.line_copy = Some(text);
        match (cut, self.shown_tab()) {
            (true, _) => self.apply_silently(Command::CutLine, Follow::Reveal),
            (false, Some(editor)) => self.select_line(editor.cursor().line),
            (false, None) => {}
        }
    }

    /// Ответ на запрос вставки. Текст вставляется, только если с момента запроса не изменились
    /// ни текст, ни курсор, ни выделение: иначе он лёг бы не туда, куда его просили.
    pub(crate) fn pasted(&mut self, pasted: Result<Option<String>, String>) {
        let asked = match self.pasting.take() {
            // Вставку просила строка ввода: в неё идёт первая строка текста, если она ещё
            // открыта.
            Some(Pasting::Prompt(id)) => {
                if let (Some(prompt), Ok(Some(text))) = (&mut self.find.prompt, &pasted)
                    && prompt.id == id
                {
                    prompt
                        .field
                        .insert(text.lines().next().unwrap_or_default().trim());
                    self.refresh();
                }
                return;
            }
            Some(Pasting::Editor(place)) => place,
            // Ответ, которого никто не ждёт.
            None => return,
        };
        let now = self.shown_tab().map(place);
        match pasted {
            // Пока клавиши у панели файлов или строки ввода, текст не правится: вставка легла бы
            // вслепую, а найденные вхождения устарели бы.
            Ok(Some(text))
                if Some(&asked) == now.as_ref()
                    && !self.browsing
                    && (self.find.prompt.is_none() || self.peeking()) =>
            {
                let command = match asked.3 {
                    None if self.line_copy.as_ref() == Some(&text) => Command::InsertLine(text),
                    _ => Command::Insert(text),
                };
                self.apply_silently(command, Follow::Reveal);
            }
            Ok(Some(_)) => self.say(PASTE_DROPPED.into()),
            Ok(None) => {}
            Err(error) => self.fail(format!("буфер обмена: {error}")),
        }
    }
}

/// Место, в которое вставка легла бы сейчас.
fn place(editor: &Editor) -> Place {
    (
        editor.buffer().path().to_owned(),
        editor.state(),
        editor.cursor(),
        editor.selection(),
    )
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

/// Что делать по Ctrl+C, Ctrl+X или Ctrl+V.
#[derive(Debug, PartialEq)]
pub(crate) enum Exchange {
    Paste,
    /// Скопировать выделение; `cut` - затем удалить его.
    Copy {
        cut: bool,
    },
    /// Скопировать строку курсора целиком, `cut` - затем удалить её: выделения нет.
    Line {
        cut: bool,
    },
    /// Сообщить, что буфер обмена занят.
    Busy,
}

/// Пока на запрос вставки нет ответа (`busy`), поток буфера обмена занят: копирование встало бы
/// в очередь за ним, и вырезание удалило бы текст, не скопировав его.
pub(crate) fn exchange(letter: char, busy: bool, selected: bool) -> Exchange {
    match (letter, busy, selected) {
        ('v', false, _) => Exchange::Paste,
        (_, true, _) => Exchange::Busy,
        (_, false, true) => Exchange::Copy { cut: letter == 'x' },
        (_, false, false) => Exchange::Line { cut: letter == 'x' },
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
    /// Открыта строка ввода.
    prompt: bool,
}

/// Кто забирает клавишу.
#[derive(Debug, PartialEq)]
enum Route {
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
fn route(keys: Keys) -> Route {
    let answer = match keys.key {
        Key::Named(NamedKey::Enter) => Some(true),
        Key::Named(NamedKey::Delete) => Some(false),
        _ => None,
    };

    match answer.filter(|_| keys.ctrl && keys.permits) {
        _ if keys.modal => Route::Modal,
        _ if keys.menu => Route::Menu,
        _ if keys.asking && !keys.ctrl => Route::Question,
        _ if keys.panel => Route::Panel,
        Some(allowed) => Route::Permit(allowed),
        None if keys.peeking && *keys.key == Key::Named(NamedKey::Escape) => Route::Dismiss,
        None if keys.prompt && !keys.peeking => Route::Prompt,
        None => Route::Rest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{text, with_tab};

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
        assert_eq!(settle(0, 1, 9, title), 1);
        assert_eq!(scroll_lines(&end, 1.0, 5.0), Some(TO_EDGE));
        assert_eq!(scroll_lines(&named(NamedKey::PageUp), 1.0, 5.0), Some(-5.0));
    }

    #[test]
    fn hidden_tab_is_not_edited_under_setup() {
        let (mut app, _events) = with_tab("setup.txt", "abc");
        assert!(app.apply(Command::Type("x".into()), Follow::Reveal));
        assert!(!app.apply(
            Command::Move {
                motion: Motion::Right,
                select: false
            },
            Follow::Reveal
        ));
        assert_eq!(text(&app), "xabc");
        assert!(app.editable());
        app.setup.shown = Some((0, 0));
        assert!(!app.editable());
        assert!(!app.apply(Command::Type("y".into()), Follow::Reveal));
        for letter in ['z', 'y', 'd', 'x', 'v', 'a'] {
            app.chord(letter, false, false);
        }
        app.apply_silently(Command::Type("y".into()), Follow::Reveal);
        assert_eq!(text(&app), "xabc");
        assert_eq!(app.tabs.len(), 1);
        app.chord('w', false, false);
        assert_eq!(app.tabs.len(), 1);
        app.setup.shown = None;
        app.chord('z', false, false);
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
            Follow::Reveal,
        );
        app.chord('d', false, false);
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n");
        app.chord('d', true, false);
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n$a = 1;\n");
        app.chord('z', false, false);
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n");
        app.chord('z', true, false);
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n$a = 1;\n");
        app.chord('z', false, false);
        app.chord('y', false, false);
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n$a = 1;\n");
        app.chord('a', false, false);
        assert!(app.tabs[0].selection().is_some());
    }

    #[test]
    fn refused_ctrl_edit_says_why() {
        let (mut app, _events) = with_tab("refused.php", "<?php\n");
        app.browsing = true;
        app.chord('d', false, false);
        assert_eq!(text(&app), "<?php\n");
        assert_eq!(app.notice.as_deref(), Some(BROWSING));
        app.browsing = false;
        app.begin(crate::chrome::status::Work::Opening);
        app.chord('d', true, false);
        assert_eq!(app.notice.as_deref(), Some(OPENING));
        assert_eq!(text(&app), "<?php\n");
        assert!(app.busy.finish(crate::chrome::status::Work::Opening));
        app.chord('d', false, false);
        assert_eq!(text(&app), "<?php\n<?php\n");
    }

    #[test]
    fn paste_after_edit_is_dropped() {
        let (mut app, _events) = with_tab("paste.txt", "abc");
        app.pasting = Some(Pasting::Editor(place(&app.tabs[0])));
        app.pasted(Ok(Some("P".into())));
        assert_eq!(text(&app), "Pabc");
        app.pasting = Some(Pasting::Editor(place(&app.tabs[0])));
        app.apply_silently(Command::Type("x".into()), Follow::Reveal);
        app.pasted(Ok(Some("Q".into())));
        assert_eq!(text(&app), "Pxabc");
        assert_eq!(app.notice.as_deref(), Some(PASTE_DROPPED));
    }

    #[test]
    fn line_cut_is_pasted_above_only_as_the_same_text() {
        let (mut app, _events) = with_tab("line.txt", "раз\nдва\n");
        app.copy_line(app.tabs[0].line_text(), true);
        assert_eq!(text(&app), "два\n");
        app.pasting = Some(Pasting::Editor(place(&app.tabs[0])));
        app.pasted(Ok(Some("раз\n".into())));
        assert_eq!(text(&app), "раз\nдва\n");
        // Другой текст и вставка вместо выделения ложатся на место курсора.
        app.pasting = Some(Pasting::Editor(place(&app.tabs[0])));
        app.pasted(Ok(Some("x".into())));
        assert_eq!(text(&app), "раз\nxдва\n");
        app.apply_silently(Command::SelectAll, Follow::Reveal);
        app.pasting = Some(Pasting::Editor(place(&app.tabs[0])));
        app.pasted(Ok(Some("раз\n".into())));
        assert_eq!(text(&app), "раз\n");
    }

    #[test]
    fn copied_line_stays_selected_and_is_pasted_above() {
        let (mut app, _events) = with_tab("line.txt", "раз\nдва\n");
        app.apply_silently(
            Command::Place {
                cursor: pepe_core::Cursor { line: 0, column: 1 },
                select: false,
            },
            Follow::Reveal,
        );
        app.copy_line(app.tabs[0].line_text(), false);
        assert_eq!(text(&app), "раз\nдва\n");
        assert_eq!(app.tabs[0].selected_text().as_deref(), Some("раз"));
        app.apply_silently(
            Command::Move {
                motion: Motion::Lines(1),
                select: false,
            },
            Follow::Reveal,
        );
        app.pasting = Some(Pasting::Editor(place(&app.tabs[0])));
        app.pasted(Ok(Some("раз\n".into())));
        assert_eq!(text(&app), "раз\nраз\nдва\n");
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
        assert_eq!(route(Keys { ..idle }), Route::Rest);
        // Список забирает всё, даже при вопросе и строке ввода.
        let all = Keys {
            menu: true,
            asking: true,
            prompt: true,
            ..idle
        };
        assert_eq!(route(all), Route::Menu);
        // Окошко забирает всё, даже сочетания.
        let modal = Keys {
            modal: true,
            menu: true,
            ctrl: true,
            ..idle
        };
        assert_eq!(route(modal), Route::Modal);
        // Вопрос забирает клавиши без Ctrl, сочетания идут дальше.
        assert_eq!(
            route(Keys {
                asking: true,
                ..idle
            }),
            Route::Question
        );
        assert_eq!(
            route(Keys {
                asking: true,
                ctrl: true,
                ..idle
            }),
            Route::Rest
        );
        assert_eq!(
            route(Keys {
                asking: true,
                panel: true,
                ..idle
            }),
            Route::Question
        );
        // Ctrl+Enter отвечает на запрос разрешения, только если он есть.
        let answer = Keys {
            ctrl: true,
            key: &enter,
            permits: true,
            prompt: true,
            ..idle
        };
        assert_eq!(route(answer), Route::Permit(true));
        let typed = Keys {
            ctrl: true,
            key: &enter,
            prompt: true,
            ..idle
        };
        assert_eq!(route(typed), Route::Prompt);
        // У предпросмотра поиска Esc закрывает окошко, остальное правит текст.
        let peek = Keys {
            peeking: true,
            prompt: true,
            ..idle
        };
        assert_eq!(
            route(Keys {
                key: &escape,
                ..peek
            }),
            Route::Dismiss
        );
        assert_eq!(route(peek), Route::Rest);
        assert_eq!(
            route(Keys {
                prompt: true,
                ..idle
            }),
            Route::Prompt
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

    #[test]
    fn busy_clipboard_neither_copies_nor_cuts() {
        assert_eq!(exchange('v', false, false), Exchange::Paste);
        assert_eq!(exchange('v', false, true), Exchange::Paste);
        assert_eq!(exchange('c', false, true), Exchange::Copy { cut: false });
        assert_eq!(exchange('x', false, true), Exchange::Copy { cut: true });
        assert_eq!(exchange('x', false, false), Exchange::Line { cut: true });
        assert_eq!(exchange('c', false, false), Exchange::Line { cut: false });
        assert_eq!(exchange('x', true, false), Exchange::Busy);
        assert_eq!(exchange('x', true, true), Exchange::Busy);
        assert_eq!(exchange('c', true, true), Exchange::Busy);
        assert_eq!(exchange('v', true, false), Exchange::Busy);
        assert_eq!(exchange('c', true, false), Exchange::Busy);
    }
}
