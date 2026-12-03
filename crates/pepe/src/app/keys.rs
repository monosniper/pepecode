use pepe_core::{Command, Editor, Motion};
use winit::{
    event::KeyEvent,
    event_loop::ActiveEventLoop,
    keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
};

use super::{App, Ask, Follow, Place, rows, setup};

/// Текст, который вставляет клавиша Tab.
const INDENT: &str = "    ";
const CLIPBOARD_BUSY: &str = "буфер обмена ждёт ответа на прошлую вставку";
const PASTE_DROPPED: &str = "вставка отменена: текст или курсор изменились, пока она шла";

impl App {
    /// Движение курсора с клавиатуры; с Shift тянет выделение.
    fn press(&mut self, motion: Motion) {
        let select = self.mouse.modifiers.shift_key();
        self.act(Command::Move { motion, select }, Follow::Reveal);
    }

    /// Страница вниз (`sign` 1) или вверх (-1): курсор и область просмотра вместе.
    fn turn_page(&mut self, sign: isize) {
        if let Some(surface) = &self.surface {
            let lines = sign * rows(surface.window(), self.split) as isize;
            let select = self.mouse.modifiers.shift_key();
            let motion = Motion::Lines(lines);
            self.act(
                Command::Move { motion, select },
                Follow::Glide(lines as f64),
            );
        }
    }

    pub(super) fn key(&mut self, event: KeyEvent, event_loop: &ActiveEventLoop) {
        self.mouse.clicked = None;
        self.checks.tip = None;
        self.hide_info();
        // Список дополнения забирает только свои клавиши; с остальными он закрывается.
        let completing = self.menu.as_ref().is_some_and(|menu| menu.completing());
        if completing && self.completion_key(&event.logical_key) {
            return;
        }
        let (ctrl, shift) = (
            self.mouse.modifiers.control_key(),
            self.mouse.modifiers.shift_key(),
        );
        let route = route(Keys {
            menu: self.menu.is_some(),
            asking: self.question().is_some() && !self.browsing && self.find.prompt.is_none(),
            ctrl,
            // Место клавиши, а не её символ: сочетание не зависит от раскладки.
            panel: self.mouse.modifiers.alt_key()
                && event.physical_key == PhysicalKey::Code(KeyCode::Digit1),
            key: &event.logical_key,
            permits: !self.talk.permits.is_empty(),
            peeking: self.peeking(),
            prompt: self.find.prompt.is_some(),
        });
        // Удаление ждёт второго нажатия Delete подряд: любая другая клавиша его отменяет.
        let deleting = event.logical_key == Key::Named(NamedKey::Delete);
        if !matches!(route, Route::Menu | Route::Question) && !deleting {
            self.file_ops.doomed = None;
        }
        match route {
            Route::Menu => return self.menu_key(&event.logical_key, event.text.as_deref()),
            Route::Question => return self.question_key(&event.logical_key, event_loop),
            Route::Panel => return self.toggle_panel(),
            Route::Permit(allowed) => {
                self.file_ops.doomed = None;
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
            return self.open_setup(if shift { setup::CONNECTIONS } else { 0 });
        }
        if ctrl && let Some(letter) = shortcut(&event.logical_key, event.physical_key) {
            match letter {
                // Предпросмотр Markdown справа от текста включается и выключается.
                'v' if shift => {
                    self.markdown = !self.markdown;
                    self.redraw();
                }
                // Правка текста, пока клавиши принимает панель файлов, шла бы вслепую, а пока
                // открывается файл - в прежний.
                'z' | 'y' | 'a' | 'x' | 'v' if self.browsing || self.opening() => {}
                // Удержание клавиши не ставит запись в очередь повторно.
                's' if !event.repeat && !self.tabs.is_empty() => {
                    // Предупреждение о закрытии вкладки гаснет: после отказа записи закрытие
                    // начинается с него заново, а ошибка записи видна в строке статуса.
                    self.notice = None;
                    let next = self.guard.save();
                    self.follow(next, event_loop);
                }
                'd' if !self.browsing && !self.opening() => {
                    self.act(Command::Duplicate, Follow::Reveal);
                }
                'z' if shift => self.act(Command::Redo, Follow::Reveal),
                'z' => self.act(Command::Undo, Follow::Reveal),
                'y' => self.act(Command::Redo, Follow::Reveal),
                'a' if self.mouse.modifiers.alt_key() => self.toggle_blame(),
                'a' => self.act(Command::SelectAll, Follow::Stay),
                'c' | 'x' | 'v' => self.exchange(letter),
                'o' if !event.repeat => self.choose(),
                'f' if shift => self.ask(Ask::Grep),
                'f' => self.ask(Ask::Find),
                // Ctrl+Shift+N - поиск файла по имени, как в IDEA; Ctrl+P - то же.
                'p' => self.ask(Ask::File),
                'n' if shift => self.ask(Ask::File),
                // Ctrl+N - класс, метод или константа по части имени, как в IDEA.
                'n' => self.ask(Ask::Symbol),
                'l' if shift && self.has_project() => self.saved(),
                'l' => self.ask(Ask::Chat),
                'b' if shift => self.ask(Ask::Branch),
                'g' if shift => self.ask(Ask::Checkout),
                'b' if event.repeat || self.opening() => {}
                'b' if self.mouse.modifiers.alt_key() => self.define("textDocument/implementation"),
                'b' => self.define("textDocument/definition"),
                // В окне просмотра сочетание возвращает список изменённых файлов.
                'm' if shift && self.review.base.is_some() => self.review(true),
                'm' if shift => self.ask(Ask::Review),
                // Удержание клавиши не закрывает вкладку за вкладкой и не подтверждает предупреждение.
                'w' if !event.repeat => self.close(self.active),
                _ => {}
            }

            return;
        }
        if ctrl && event.logical_key == Key::Named(NamedKey::Tab) {
            return self.cycle(if shift { -1 } else { 1 });
        }
        if self.setup.is_some() {
            return self.setup_key(&event.logical_key);
        }
        if self.is_welcome() {
            return self.greet(&event.logical_key);
        }
        // Файл открывается: клавиша, набранная до его показа, правила бы прежний.
        if self.opening() {
            return;
        }
        if self.browsing {
            return self.browse(&event.logical_key, event.repeat);
        }
        // Escape из редактора тоже возвращает дерево на место списка в панели.
        if self.find.listing && event.logical_key == Key::Named(NamedKey::Escape) {
            self.find.listing = false;

            return self.redraw();
        }
        // Картинка: `+`, `-`, `0` - масштаб.
        if let Some(text) = &event.text
            && self.zoom_key(text)
        {
            return;
        }
        // Архив: Enter распаковывает, стрелки и страницы листают список файлов.
        if self.shown_archive().is_some() {
            let page = 20.0;
            let lines = match event.logical_key {
                Key::Named(NamedKey::Enter) if !event.repeat => return self.unpack(),
                Key::Named(NamedKey::ArrowUp) => -1.0,
                Key::Named(NamedKey::ArrowDown) => 1.0,
                Key::Named(NamedKey::PageUp) => -page,
                Key::Named(NamedKey::PageDown) => page,
                Key::Named(NamedKey::Home) => -1e9,
                Key::Named(NamedKey::End) => 1e9,
                _ => 0.0,
            };
            if lines != 0.0 && self.archive_wheel(crate::scroll::Wheel::Push(lines)) {
                self.redraw();
            }
            return;
        }
        // PDF листается клавишами: стрелки, страница, начало и конец.
        if self.shown_pdf().is_some() {
            let lines = match event.logical_key {
                Key::Named(NamedKey::ArrowUp) => -3.0,
                Key::Named(NamedKey::ArrowDown) => 3.0,
                Key::Named(NamedKey::PageUp) => -self.pdf_page_lines(),
                Key::Named(NamedKey::PageDown) => self.pdf_page_lines(),
                Key::Named(NamedKey::Home) => -1e9,
                Key::Named(NamedKey::End) => 1e9,
                _ => 0.0,
            };
            if lines != 0.0 && self.pdf_wheel(crate::scroll::Wheel::Push(lines)) {
                self.redraw();
            }
            return;
        }
        match event.logical_key {
            // Использования того, что под курсором: Alt+F7 и Shift+F12.
            Key::Named(NamedKey::F7) if self.mouse.modifiers.alt_key() && !event.repeat => {
                self.define("textDocument/references")
            }
            Key::Named(NamedKey::F12) if shift && !event.repeat => {
                self.define("textDocument/references")
            }
            // F7 без Alt - следующее изменённое место файла, с Shift - предыдущее.
            Key::Named(NamedKey::F7) => self.hop(if shift { -1 } else { 1 }),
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
            Key::Named(NamedKey::Enter) => self.act(Command::NewLine, Follow::Reveal),
            // Shift+Tab ничего не вставляет.
            Key::Named(NamedKey::Tab) if shift => {}
            Key::Named(NamedKey::Tab) => self.act(Command::Insert(INDENT.into()), Follow::Reveal),
            Key::Named(NamedKey::Backspace) => {
                let motion = if ctrl { Motion::WordLeft } else { Motion::Left };
                self.act(Command::Delete(motion), Follow::Reveal);
                // Открытый список дополнения сужается обратно по стёртому.
                if completing {
                    self.complete(None);
                }
            }
            Key::Named(NamedKey::Delete) => {
                let motion = if ctrl {
                    Motion::WordRight
                } else {
                    Motion::Right
                };
                self.act(Command::Delete(motion), Follow::Reveal);
            }
            _ => {
                let modified =
                    ctrl || self.mouse.modifiers.alt_key() || self.mouse.modifiers.super_key();
                if let Some(text) = event.text
                    && !modified
                    && !text.chars().any(char::is_control)
                {
                    self.act(Command::Type(text.as_str().into()), Follow::Reveal);
                    self.complete(Some(&text));
                }
            }
        }
    }

    /// Ctrl+C, Ctrl+X и Ctrl+V.
    pub(super) fn exchange(&mut self, letter: char) {
        let (Some(clipboard), Some(editor)) = (&self.clipboard, self.tabs.get(self.active)) else {
            return;
        };
        match exchange(letter, self.pasting.is_some(), editor.selection().is_some()) {
            Exchange::Paste => {
                self.pasting = Some(place(editor));
                clipboard.paste();
            }
            Exchange::Copy { cut } => {
                if let Some(text) = editor.selected_text() {
                    clipboard.copy(text);
                }
                if cut {
                    self.act(Command::Delete(Motion::Left), Follow::Reveal);
                }
            }
            Exchange::Busy => self.say(CLIPBOARD_BUSY.into()),
            Exchange::Nothing => {}
        }
    }

    /// Ответ на запрос вставки. Текст вставляется, только если с момента запроса не изменились
    /// ни текст, ни курсор, ни выделение: иначе он лёг бы не туда, куда его просили.
    pub(super) fn pasted(&mut self, pasted: Result<Option<String>, String>) {
        // Вставку просила строка ввода: в неё идёт первая строка текста.
        if std::mem::take(&mut self.find.pasting_prompt) {
            if let (Some(prompt), Ok(Some(text))) = (&mut self.find.prompt, &pasted) {
                prompt.insert(text.lines().next().unwrap_or_default().trim());
                self.refresh();
            }
            return;
        }
        let asked = self.pasting.take();
        let now = self.tabs.get(self.active).map(place);
        match pasted {
            // Пока клавиши у панели файлов или строки ввода, текст не правится: вставка легла бы
            // вслепую, а найденные вхождения устарели бы.
            Ok(Some(text))
                if asked == now
                    && !self.browsing
                    && (self.find.prompt.is_none() || self.peeking()) =>
            {
                self.act(Command::Insert(text), Follow::Reveal);
            }
            Ok(Some(_)) => self.say(PASTE_DROPPED.into()),
            Ok(None) => {}
            Err(error) => self.say(format!("буфер обмена: {error}")),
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

/// Буква сочетания с Ctrl: латинская буква раскладки, а если клавиша даёт букву другого
/// алфавита - буква, стоящая на этой клавише в QWERTY.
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

pub(super) fn shortcut(logical: &Key, physical: PhysicalKey) -> Option<char> {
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
enum Exchange {
    Paste,
    /// Скопировать выделение; `cut` - затем удалить его.
    Copy {
        cut: bool,
    },
    /// Сообщить, что буфер обмена занят.
    Busy,
    Nothing,
}

/// Пока на запрос вставки нет ответа (`busy`), поток буфера обмена занят: копирование встало бы
/// в очередь за ним, и вырезание удалило бы текст, не скопировав его.
fn exchange(letter: char, busy: bool, selected: bool) -> Exchange {
    match (letter, busy, selected) {
        ('v', false, _) => Exchange::Paste,
        ('v', true, _) | (_, true, true) => Exchange::Busy,
        (_, false, true) => Exchange::Copy { cut: letter == 'x' },
        (_, _, false) => Exchange::Nothing,
    }
}

/// Что известно о нажатой клавише и о том, что сейчас ждёт клавиш.
#[derive(Clone, Copy)]
struct Keys<'a> {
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

/// Порядок перехвата клавиши: открытый список, вопрос о файле (сочетания с Ctrl идут мимо
/// него, а правку под вопросом не пускает `act`), панель файлов, ответ на запрос разрешения,
/// предпросмотр поиска, строка ввода; остальное - сочетаниям и редактору.
fn route(keys: Keys) -> Route {
    let answer = match keys.key {
        Key::Named(NamedKey::Enter) => Some(true),
        Key::Named(NamedKey::Delete) => Some(false),
        _ => None,
    };

    match answer.filter(|_| keys.ctrl && keys.permits) {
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

    #[test]
    fn key_goes_to_whoever_waits_for_it_first() {
        let (enter, escape, letter) = (
            Key::Named(NamedKey::Enter),
            Key::Named(NamedKey::Escape),
            Key::Character("a".into()),
        );
        let idle = Keys {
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
        assert_eq!(exchange('x', false, false), Exchange::Nothing);
        assert_eq!(exchange('x', true, true), Exchange::Busy);
        assert_eq!(exchange('c', true, true), Exchange::Busy);
        assert_eq!(exchange('v', true, false), Exchange::Busy);
        assert_eq!(exchange('c', true, false), Exchange::Nothing);
    }
}
