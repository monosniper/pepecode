//! Клавиатура: сочетания, ввод текста, буфер обмена по Ctrl+C/X/V.

use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

use crate::text::{Text, t};

pub(crate) mod carets;
pub(crate) mod clipboard;

pub(crate) use clipboard::{CLIPBOARD_BUSY, Exchange, exchange};

/// Чаты Claude (Ctrl+L, Ctrl+Shift+L) на этапе 1 спрятаны: сочетания ничего не делают.
pub(crate) const CHATS: bool = false;
pub(crate) const UNDER_SETUP: &str = t(Text::EditInSettings);
pub(crate) const BROWSING: &str = t(Text::EditInFiles);
pub(crate) const OPENING: &str = t(Text::EditWhileOpening);
pub(crate) const NOT_EDITABLE: &str = t(Text::EditNotEditable);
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
pub(crate) struct Keys<'a> {
    /// Показано модальное окошко окна.
    pub(crate) modal: bool,
    pub(crate) menu: bool,
    /// Показан вопрос о файле показанной вкладки.
    pub(crate) asking: bool,
    pub(crate) ctrl: bool,
    /// Alt+1 по месту клавиши.
    pub(crate) panel: bool,
    pub(crate) key: &'a Key,
    /// Есть запросы разрешений от чатов.
    pub(crate) permits: bool,
    /// Открыт предпросмотр поиска по проекту с редактором.
    pub(crate) peeking: bool,
    /// Клавиши у открытой строки ввода (`Prompt::typing`, без предпросмотра поиска по проекту).
    pub(crate) prompt: bool,
}

/// Кто забирает клавишу.
#[derive(Debug, PartialEq)]
pub(crate) enum KeyOwner {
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
pub(crate) fn route(keys: Keys) -> KeyOwner {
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
mod today;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::tests::{text, with_tab};
    use crate::editor::commands::ScrollAfter;
    use crate::keymap::pressed::press::pressed;
    use crate::search::prompt::PromptKind;
    use pepe_core::Command;
    use pepe_core::Motion;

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
        let (mut app, events) = with_tab("find.txt", "foo\nbar\nfoo\n");
        let (clipboard, copied) = crate::infra::clipboard::Clipboard::headless();
        app.parts.board.attach(clipboard);
        app.ask(PromptKind::Find);
        app.parts.prompt.type_in("foo");
        app.refresh();
        found(&mut app, &events);
        let at = |line, column| pepe_core::Cursor { line, column };
        let place = |app: &mut App, cursor| {
            let select = false;
            app.apply_silently(Command::Place { cursor, select }, ScrollAfter::Stay);
        };
        assert_eq!(app.route(&pressed("Ctrl+X")), KeyOwner::Prompt);
        // Щелчок в текст: клавиши у редактора, строка поиска открыта.
        app.find_keys(true);
        assert_eq!(app.route(&pressed("Ctrl+X")), KeyOwner::Rest);
        place(&mut app, at(1, 0));
        app.ctrl_letter('x', &pressed("Ctrl+X"));
        assert_eq!(text(&app), "foo\nfoo\n");
        assert!(matches!(
            copied.try_recv(),
            Ok(crate::infra::clipboard::Request::Copy(_))
        ));
        // Подсветка идёт за правкой, курсор остаётся на месте.
        found(&mut app, &events);
        assert_eq!(*app.parts.search.found(), [(0, 0, 3), (1, 0, 3)]);
        assert_eq!(crate::app::tests::tab(&app, 0).cursor(), at(1, 0));
        assert_eq!(app.route(&pressed("Z")), KeyOwner::Rest);
        app.apply_silently(Command::Type("z".into()), ScrollAfter::Reveal);
        assert_eq!(text(&app), "foo\nzfoo\n");
        assert!(app.parts.prompt.asking(&[PromptKind::Find]));
        found(&mut app, &events);
        assert_eq!(*app.parts.search.found(), [(0, 0, 3), (1, 1, 4)]);
        // F3 из текста - к следующему найденному.
        place(&mut app, at(0, 0));
        assert!(app.find_key(&pressed("F3")));
        assert_eq!(
            crate::app::tests::tab(&app, 0).selection(),
            Some((at(1, 1), at(1, 4)))
        );
        // Ctrl+F возвращает клавиши в поле, выделенное - в поиск.
        place(&mut app, at(1, 0));
        app.apply_silently(Command::SelectWord(at(1, 0)), ScrollAfter::Stay);
        app.ctrl_letter('f', &pressed("Ctrl+F"));
        assert_eq!(app.route(&pressed("Z")), KeyOwner::Prompt);
        assert_eq!(app.parts.prompt.line().unwrap().field.text, "zfoo");
        // Esc из текста закрывает строку поиска.
        app.find_keys(true);
        assert!(app.find_key(&pressed("Esc")));
        assert!(app.parts.prompt.line().is_none());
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
        app.parts.chrome.set_setup(Some((0, 0)));
        assert!(!app.editable());
        assert!(!app.apply(Command::Type("y".into()), ScrollAfter::Reveal));
        for letter in ['z', 'y', 'd', 'x', 'v', 'a'] {
            app.ctrl_letter(letter, &pressed(&format!("Ctrl+{letter}")));
        }
        app.apply_silently(Command::Type("y".into()), ScrollAfter::Reveal);
        assert_eq!(text(&app), "xabc");
        assert_eq!(app.parts.panes.len(), 1);
        app.ctrl_letter('w', &pressed("Ctrl+W"));
        assert_eq!(app.parts.panes.len(), 1);
        app.parts.chrome.set_setup(None);
        app.ctrl_letter('z', &pressed("Ctrl+Z"));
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
        app.ctrl_letter('d', &pressed("Ctrl+D"));
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n");
        app.ctrl_letter('d', &pressed("Ctrl+Shift+D"));
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n$a = 1;\n");
        app.ctrl_letter('z', &pressed("Ctrl+Z"));
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n");
        app.ctrl_letter('z', &pressed("Ctrl+Shift+Z"));
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n$a = 1;\n");
        app.ctrl_letter('z', &pressed("Ctrl+Z"));
        app.ctrl_letter('y', &pressed("Ctrl+Y"));
        assert_eq!(text(&app), "<?php\n$a = 1;\n$a = 1;\n$a = 1;\n");
        app.ctrl_letter('a', &pressed("Ctrl+A"));
        assert!(crate::app::tests::tab(&app, 0).selection().is_some());
    }

    #[test]
    fn ctrl_letters_go_by_the_key_place_on_the_russian_layout() {
        use crate::app::tests::{press, press_ru};
        let (mut app, _events) = with_tab("ru.txt", "abc\n");
        // "В" на месте D: Ctrl+D повторяет строку.
        press_ru(&mut app, "Ctrl+В");
        assert_eq!(text(&app), "abc\nabc\n");
        press(&mut app, "Ctrl+Z");
        assert_eq!(text(&app), "abc\n");
    }

    #[test]
    fn refused_ctrl_edit_says_why() {
        let (mut app, _events) = with_tab("refused.php", "<?php\n");
        app.focus(true);
        app.ctrl_letter('d', &pressed("Ctrl+D"));
        assert_eq!(text(&app), "<?php\n");
        assert_eq!(app.parts.notice.text(), Some(BROWSING));
        app.focus(false);
        app.begin(crate::chrome::status::BackgroundWork::Opening);
        app.ctrl_letter('d', &pressed("Ctrl+Shift+D"));
        assert_eq!(app.parts.notice.text(), Some(OPENING));
        assert_eq!(text(&app), "<?php\n");
        assert!(
            app.parts
                .busy
                .finish(crate::chrome::status::BackgroundWork::Opening)
        );
        app.ctrl_letter('d', &pressed("Ctrl+D"));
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
