//! Сценарии правки строк целиком: комментарий.

use pepe_lib::keymap::key_press::press;
use pepe_ui::{
    keys::KeyAction,
    text::{UiText, t},
};

use super::{
    harness::{Harness, in_both_orders},
    texts::{carets_text, delete_on_disk, menu_area, menu_texts},
};
use crate::{
    config::{msg::ConfigMsg, view::Language},
    exec::input::Button,
};

const CODE: &str = "fn a() {\n    b();\n\n\tc();\n}\n";

/// Щёлкает правой кнопкой по началу строки `line` и выбирает пункт действия `action`.
fn choose_in_menu(h: &mut Harness, name: &str, line: usize, action: KeyAction) {
    let point = h.at(&h.text_area(name), line, 0);
    h.click_at(point, Button::Right);
    h.click_label(&menu_area(), action.name());
}

#[test]
fn comment_key_marks_the_selected_lines_and_takes_the_marks_off() {
    in_both_orders(&[("a.rs", CODE)], |h| {
        h.open("a.rs", false);
        h.key("Down");
        h.key("End");
        for _ in 0..3 {
            h.key("Shift+Down");
        }
        h.key("Shift+Home");
        assert_eq!(
            carets_text(h, "a.rs"),
            "4:0-1:8",
            "последняя строка не входит"
        );
        h.key("Ctrl+Slash");
        let commented = "fn a() {\n    // b();\n\n\t// c();\n}\n";
        assert_eq!(h.text("a.rs"), commented);
        assert_eq!(carets_text(h, "a.rs"), "4:0-1:11");
        // На русской раскладке та же клавиша даёт точку.
        h.exec.key(&press::pressed_ru("Ctrl+."));
        assert_eq!(h.text("a.rs"), CODE);
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.rs"), commented, "снятие - один шаг отмены");
        h.key("Ctrl+Z");
        assert_eq!((h.text("a.rs"), h.dirty("a.rs")), (CODE.into(), false));
        // Удержанная клавиша не ставит и не снимает комментарий снова и снова.
        h.key("Ctrl+Slash");
        h.repeat("Ctrl+Slash");
        assert_eq!(h.text("a.rs"), commented);
    });
}

#[test]
fn every_caret_comments_its_line_once() {
    in_both_orders(&[("a.py", "a\nb\nc\n")], |h| {
        h.open("a.py", false);
        h.key("Ctrl+Alt+Down");
        h.key("Ctrl+Slash");
        assert_eq!(h.text("a.py"), "# a\n# b\nc\n");
        assert_eq!(carets_text(h, "a.py"), "0:2 1:2");
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.py"), "a\nb\nc\n");
        assert_eq!(carets_text(h, "a.py"), "0:0 1:0");
    });
}

#[test]
fn comment_follows_the_language_of_the_file() {
    let files = [
        ("a.css", "b {}\r\n", "/* b {} */\r\n"),
        ("a.html", "<b>\n", "<!-- <b> -->\n"),
        ("a.sql", "select 1\n", "-- select 1\n"),
        ("a.json", "{}\n", "{}\n"),
        ("a.txt", "раз\n", "раз\n"),
    ];
    in_both_orders(&files.map(|(name, text, _)| (name, text)), |h| {
        for (name, text, commented) in files {
            h.open(name, false);
            h.key("Ctrl+Slash");
            assert_eq!(h.text(name), commented);
            assert_eq!(h.dirty(name), text != commented);
            // Пункт меню есть только у файла, в языке которого есть комментарии.
            let point = h.at(&h.text_area(name), 0, 0);
            h.click_at(point, Button::Right);
            let has_item = menu_texts(h).contains(&KeyAction::EditComment.name().to_owned());
            assert_eq!(has_item, text != commented, "{name}");
            h.key("Esc");
        }
        // Выключенный в настройках язык остаётся языком файла.
        h.exec.send(ConfigMsg::ToggleLanguage(Language::Css));
        h.open("a.css", false);
        choose_in_menu(h, "a.css", 0, KeyAction::EditComment);
        assert_eq!(h.text("a.css"), "b {}\r\n");
    });
}

#[test]
fn text_under_a_question_is_not_commented() {
    in_both_orders(&[("a.rs", "a\n")], |h| {
        h.open("a.rs", false);
        h.key("x");
        delete_on_disk(h, "a.rs");
        h.take_notices();
        h.key("Ctrl+Slash");
        assert_eq!(h.text("a.rs"), "xa\n");
        assert_eq!(h.notice().unwrap().0, t(UiText::EditNotEditable));
    });
}
