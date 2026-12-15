//! Фокус, окошки поверх, меню, рамка.

use super::harness::{HEIGHT, Harness, both};
use crate::{
    exec::{
        Part,
        input::Button,
        view::{AreaId, EDITOR},
    },
    layout::PROMPT,
    search::view::Prompt,
    texts::view::Caret,
};

const TWO: &[(&str, &str)] = &[
    ("a.rs", "a\n"),
    ("b.rs", "b\n"),
    ("c.rs", "c\n"),
    ("d.rs", "d\n"),
];

fn sides(h: &mut Harness) {
    h.open("a.rs", false);
    h.open("b.rs", true);
    h.click(&h.text_area("a.rs"), 0, 0);
    assert_eq!(h.focus(), h.text_area("a.rs"));
}

#[test]
fn typing_goes_to_the_text_clicked_under_an_open_search_line() {
    both(TWO, |h| {
        sides(h);
        h.key("Ctrl+F");
        assert_eq!(h.focus(), PROMPT);
        h.key("f");
        assert_eq!(h.see::<Prompt>(&()).unwrap().text, "f");
        h.click(&h.text_area("a.rs"), 0, 0);
        h.key("x");
        assert_eq!(h.text("a.rs"), "xa\n");
        assert_eq!(h.see::<Prompt>(&()).unwrap().text, "f", "строка открыта");
        // Ctrl+F из текста - снова полю.
        h.key("Ctrl+F");
        h.key("o");
        assert_eq!(h.see::<Prompt>(&()).unwrap().text, "fo");
        h.key("Ctrl+F");
        assert!(
            h.see::<Prompt>(&()).is_none(),
            "Ctrl+F в поле закрывает строку"
        );
        assert_eq!(h.focus(), h.text_area("a.rs"));
    });
}

#[test]
fn panel_chosen_while_searching_keeps_the_keys_after_esc() {
    both(TWO, |h| {
        sides(h);
        h.key("Ctrl+F");
        h.key("Ctrl+2");
        assert_eq!(h.focus(), PROMPT, "клавиши у строки, как в main");
        h.key("Esc");
        h.key("x");
        assert_eq!(
            (h.text("a.rs"), h.text("b.rs")),
            ("a\n".into(), "xb\n".into())
        );
    });
}

#[test]
fn panel_chosen_by_keys_after_a_click_gets_the_typing() {
    both(TWO, |h| {
        sides(h);
        h.key("Ctrl+2");
        h.key("x");
        assert_eq!(
            (h.text("a.rs"), h.text("b.rs")),
            ("a\n".into(), "xb\n".into())
        );
        h.click(&h.text_area("a.rs"), 0, 0);
        h.key("y");
        assert_eq!(h.text("a.rs"), "ya\n");
    });
}

#[test]
fn search_line_narrows_the_text_below_it() {
    both(TWO, |h| {
        h.open("a.rs", false);
        let height = |h: &Harness| crate::exec::place_of(&h.exec, &EDITOR).unwrap().height;
        let before = height(h);
        h.key("Ctrl+F");
        assert_eq!(height(h), before - super::harness::LINE);
        h.key("Esc");
        assert_eq!(height(h), before);
        h.exec.resize(800.0, HEIGHT / 2.0);
        assert!(height(h) < before);
    });
}

#[test]
fn save_question_holds_the_keys_and_the_window_button_still_works() {
    both(TWO, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+Q");
        assert!(h.popup(AreaId::Modal));
        h.key("y");
        h.key("Ctrl+Z");
        h.key("Ctrl+O");
        assert_eq!(h.text("a.rs"), "xa\n");
        assert!(h.see::<Prompt>(&()).is_none(), "Ctrl+O не действует");
        h.click(&h.text_area("a.rs"), 1, 0);
        assert_eq!(
            h.see::<Caret>(&h.path("a.rs")).unwrap().cursor.line,
            0,
            "щелчок не проходит"
        );
        // Крестик при окошке: спрошено заново, окошко одно.
        h.close_button();
        assert!(h.popup(AreaId::Modal) && !h.exec.exiting());
        h.key("Esc");
        assert!(!h.popup(AreaId::Modal) && !h.exec.exiting());
        h.key("z");
        assert_eq!(h.text("a.rs"), "xza\n");
        h.exec.close_requested();
        h.key("Enter");
        assert!(h.exec.exiting(), "записано - выход");
        assert_eq!(std::fs::read_to_string(h.path("a.rs")).unwrap(), "xza\n");
    });
}

#[test]
fn window_button_works_over_an_open_menu() {
    both(TWO, |h| {
        h.open("a.rs", false);
        h.menu_button();
        assert!(h.popup(AreaId::Menu));
        h.close_button();
        assert!(h.exec.exiting());
    });
}

#[test]
fn answer_dont_save_closes_the_tab_without_writing() {
    both(TWO, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+W");
        h.key("Right");
        h.key("Enter");
        assert_eq!(h.text("a.rs"), "<закрыт>");
        assert_eq!(std::fs::read_to_string(h.path("a.rs")).unwrap(), "a\n");
    });
}

/// Правки в трёх файлах, все три сменились на диске; показан `a.rs`.
fn three_questions(h: &mut Harness) {
    for name in ["c.rs", "b.rs", "a.rs"] {
        h.open(name, false);
        h.key("x");
    }
    for name in ["a.rs", "b.rs", "c.rs"] {
        h.rewrite(name, "с диска\n");
    }
    h.watched(&["a.rs", "b.rs", "c.rs"]);
    h.work();
    assert_eq!(h.questions(), 3);
}

#[test]
fn disk_question_lets_ctrl_through_and_holds_the_rest() {
    both(TWO, |h| {
        three_questions(h);
        assert!(h.visible(&h.question("a.rs")));
        h.key("y");
        assert_eq!(h.text("a.rs"), "xa\n", "буквы - нет");
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.rs"), "a\n", "Ctrl+Z - да");
        h.click(&h.text_area("a.rs"), 0, 1);
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().cursor.column, 1);
        h.key("Esc");
        assert!(
            h.visible(&h.question("a.rs")),
            "щелчок и Esc вопрос не снимают"
        );
        h.key("Enter");
        assert_eq!(h.text("a.rs"), "с диска\n");
        assert_eq!((h.questions(), h.visible(&h.question("a.rs"))), (2, false));
    });
}

#[test]
fn every_file_has_its_own_question_that_follows_its_tab() {
    both(TWO, |h| {
        three_questions(h);
        let shown = |h: &Harness| ["a.rs", "b.rs", "c.rs"].map(|name| h.visible(&h.question(name)));
        assert_eq!(shown(h), [true, false, false]);
        h.key("Ctrl+Tab");
        assert_eq!(shown(h), [false, false, true]);
        h.key("Ctrl+Tab");
        assert_eq!(shown(h), [false, true, false]);
        h.key("Left");
        h.key("Enter");
        assert_eq!(
            std::fs::read_to_string(h.path("b.rs")).unwrap(),
            "xb\n",
            "записан мой"
        );
        assert_eq!(h.questions(), 2);
        h.key("Ctrl+Tab");
        assert_eq!(
            shown(h),
            [true, false, false],
            "вернулся вопрос своего файла"
        );
        assert_eq!(h.text("a.rs"), "xa\n");
    });
}

#[test]
fn hidden_disk_question_does_not_lock_the_save_question() {
    both(TWO, |h| {
        three_questions(h);
        h.open("d.rs", false);
        h.key("y");
        h.key("Ctrl+W");
        assert!(h.popup(AreaId::Modal), "вопрос о вкладке открыт сразу");
        h.key("Right");
        h.key("Enter");
        assert_eq!(h.text("d.rs"), "<закрыт>");
        assert_eq!(h.questions(), 3);
    });
}

#[test]
fn menu_closes_by_its_own_button_and_by_a_press_outside() {
    both(TWO, |h| {
        h.open("a.rs", false);
        h.menu_button();
        assert!(h.popup(AreaId::Menu));
        h.key("x");
        assert_eq!(h.text("a.rs"), "a\n", "меню держит клавиши");
        h.menu_button();
        assert!(!h.popup(AreaId::Menu), "та же кнопка закрыла и не открыла");
        h.menu_button();
        assert!(h.popup(AreaId::Menu));
        h.click(&h.text_area("a.rs"), 5, 60);
        assert!(!h.popup(AreaId::Menu));
        h.key("x");
        assert_eq!(h.text("a.rs"), "a\nx");
    });
}

#[test]
fn second_right_press_in_the_text_closes_its_menu_wherever_it_lands() {
    both(TWO, |h| {
        h.open("a.rs", false);
        h.press(h.at(&h.text_area("a.rs"), 5, 50), Button::Right);
        assert!(h.popup(AreaId::Menu));
        h.press(h.at(&h.text_area("a.rs"), 8, 60), Button::Right);
        assert!(!h.popup(AreaId::Menu));
    });
}

#[test]
fn menu_row_does_the_same_as_its_key() {
    both(TWO, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.menu_button();
        let menu = crate::exec::view::AreaRef::new(Part::Popup, AreaId::Menu);
        h.click(&menu, 1, 1);
        assert_eq!(h.text("a.rs"), "a\n", "Отменить");
        h.menu_button();
        h.key("Down");
        h.key("Enter");
        assert_eq!(h.focus(), PROMPT, "Найти");
    });
}

#[test]
#[ignore = "вопрос к устройству: строки поиска нет в цепочке клавиш, когда клавиши у текста"]
fn esc_in_the_text_closes_the_open_search_line() {
    both(TWO, |h| {
        sides(h);
        h.key("Ctrl+F");
        h.click(&h.text_area("a.rs"), 0, 0);
        h.key("Esc");
        assert!(h.see::<Prompt>(&()).is_none());
    });
}
