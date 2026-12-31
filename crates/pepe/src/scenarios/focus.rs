//! Куда идут клавиши: фокус панелей, строка поиска, окошки поверх, меню и вопросы о файлах.

use super::{
    harness::{HEIGHT, Harness, in_both_orders},
    probes::{ObserverProbeMsg, TREE},
};
use pepe_ui::draw::{Face, Scale};

use crate::{
    disk::view::PendingWrite,
    exec::{
        ComponentCall, ComponentId,
        input::{Button, DOUBLE_CLICK_TIME},
        view::{AreaId, EDITOR, Point},
    },
    files,
    search::view::{INPUT_LINE, Prompt},
    texts::view::Caret,
};

const FILES: &[(&str, &str)] = &[
    ("a.rs", "a\n"),
    ("b.rs", "b\n"),
    ("c.rs", "c\n"),
    ("d.rs", "d\n"),
];

fn open_two_panes(h: &mut Harness) {
    h.open("a.rs", false);
    h.open("b.rs", true);
    h.click(&h.text_area("a.rs"), 0, 0);
    assert_eq!(h.focus(), h.text_area("a.rs"));
}

#[test]
fn typing_goes_to_the_text_clicked_under_an_open_search_line() {
    in_both_orders(FILES, |h| {
        open_two_panes(h);
        h.key("Ctrl+F");
        assert_eq!(h.focus(), INPUT_LINE);
        h.key("f");
        assert_eq!(h.see::<Prompt>(&()).unwrap().text, "f");
        h.focus_text_below("a.rs");
        h.key("x");
        assert_eq!(h.text("a.rs"), "xa\n");
        assert_eq!(h.see::<Prompt>(&()).unwrap().text, "f", "строка открыта");
        // Ctrl+F из текста возвращает фокус полю поиска.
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

/// Alt+1 из строки ввода выбирает дерево: оно получит клавиши, когда строка закроется. Прочие
/// сочетания окна без Ctrl строка не пропускает.
#[test]
fn alt_1_in_an_input_line_selects_the_tree() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.open("b.rs", false);
        for open_line in ["Ctrl+F", "Ctrl+Shift+F"] {
            h.click(&h.text_area("b.rs"), 0, 0);
            h.key(open_line);
            assert_eq!(h.focus(), INPUT_LINE, "{open_line}");
            h.key("Alt+Shift+Right");
            assert_eq!(h.tabs(), "!a.rs *b.rs|", "{open_line}: вкладка на месте");
            h.key("Alt+1");
            h.key("Esc");
            assert_eq!(h.focus(), files::view::TREE, "{open_line}");
        }
    });
}

#[test]
fn panel_selected_while_searching_keeps_the_keys_after_esc() {
    in_both_orders(FILES, |h| {
        open_two_panes(h);
        h.key("Ctrl+Shift+N");
        h.key("Ctrl+2");
        assert_eq!(h.focus(), INPUT_LINE, "клавиши у строки");
        h.key("Esc");
        h.key("x");
        assert_eq!(
            (h.text("a.rs"), h.text("b.rs")),
            ("a\n".into(), "xb\n".into())
        );
        // Поиск шёл в тексте другой панели, поэтому строка закрывается.
        h.key("Ctrl+F");
        h.key("Ctrl+1");
        assert!(h.see::<Prompt>(&()).is_none());
        assert_eq!(h.focus(), h.text_area("a.rs"));
    });
}

#[test]
fn panel_selected_by_keys_after_a_click_gets_the_typing() {
    in_both_orders(FILES, |h| {
        open_two_panes(h);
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
fn search_line_stands_over_the_text_and_does_not_narrow_it() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        let editor_height = |h: &Harness| crate::exec::place_of(&h.exec, &EDITOR).unwrap().height;
        let initial_height = editor_height(h);
        h.key("Ctrl+F");
        assert_eq!(editor_height(h), initial_height);
        h.key("Esc");
        h.resize(800.0, HEIGHT / 2.0);
        assert!(editor_height(h) < initial_height);
    });
}

#[test]
fn save_question_holds_the_keys_and_the_window_button_still_works() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.quit();
        assert!(h.popup(AreaId::Modal));
        h.key("y");
        h.key("Ctrl+Z");
        h.key("Ctrl+Shift+N");
        assert_eq!(h.text("a.rs"), "xa\n");
        assert!(h.see::<Prompt>(&()).is_none(), "Ctrl+O не действует");
        h.click(&h.text_area("a.rs"), 1, 0);
        assert_eq!(
            h.see::<Caret>(&h.path("a.rs")).unwrap().position.line,
            0,
            "щелчок не проходит"
        );
        // Закрытие окна при открытом окошке спрашивает заново, но второго окошка не открывает.
        h.close_button();
        assert!(h.popup(AreaId::Modal) && !h.exec.should_close());
        h.key("Esc");
        assert!(!h.popup(AreaId::Modal) && !h.exec.should_close());
        h.key("z");
        assert_eq!(h.text("a.rs"), "xza\n");
        h.exec.close_requested();
        h.key("Enter");
        assert!(!h.exec.should_close(), "запись не кончилась");
        h.settle();
        assert!(h.exec.should_close(), "записано - выход");
        assert_eq!(std::fs::read_to_string(h.path("a.rs")).unwrap(), "xza\n");
    });
}

#[test]
fn window_button_works_over_an_open_menu() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.menu_button();
        assert!(h.popup(AreaId::Menu));
        h.close_button();
        h.settle();
        assert!(h.exec.should_close());
    });
}

#[test]
fn answer_dont_save_closes_the_tab_without_writing() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+W");
        h.key("Right");
        h.key("Enter");
        assert_eq!(h.text("a.rs"), "<закрыт>");
        assert_eq!(std::fs::read_to_string(h.path("a.rs")).unwrap(), "a\n");
    });
}

/// Правит три файла и меняет все три на диске; показан `a.rs`.
fn open_three_questions(h: &mut Harness) {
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
fn disk_question_holds_the_keys_and_the_edits() {
    in_both_orders(FILES, |h| {
        open_three_questions(h);
        assert!(h.is_visible(&h.question("a.rs")));
        h.key("y");
        assert_eq!(h.text("a.rs"), "xa\n", "буквы - нет");
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.rs"), "xa\n", "правка ждёт ответа");
        h.key("Ctrl+Shift+Z");
        assert_eq!(h.text("a.rs"), "xa\n");
        h.click(&h.text_area("a.rs"), 0, 1);
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().position.column, 1);
        assert!(
            h.is_visible(&h.question("a.rs")),
            "щелчок вопроса не снимает"
        );
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!(h.text("a.rs"), "с диска\n");
        assert_eq!(
            (h.questions(), h.is_visible(&h.question("a.rs"))),
            (2, false)
        );
        h.key("y");
        h.key("Ctrl+Z");
        assert_eq!(h.text("a.rs"), "с диска\n", "ответ дан - правится");
    });
}

#[test]
fn every_file_has_its_own_question_that_follows_its_tab() {
    in_both_orders(FILES, |h| {
        open_three_questions(h);
        let visible_questions =
            |h: &Harness| ["a.rs", "b.rs", "c.rs"].map(|name| h.is_visible(&h.question(name)));
        assert_eq!(visible_questions(h), [true, false, false]);
        h.key("Ctrl+Tab");
        assert_eq!(visible_questions(h), [false, false, true]);
        h.key("Ctrl+Tab");
        assert_eq!(visible_questions(h), [false, true, false]);
        h.key("Left");
        h.key("Left");
        h.key("Enter");
        h.settle();
        assert_eq!(
            std::fs::read_to_string(h.path("b.rs")).unwrap(),
            "xb\n",
            "записан мой"
        );
        assert_eq!(h.questions(), 2);
        h.key("Ctrl+Tab");
        assert_eq!(
            visible_questions(h),
            [true, false, false],
            "вернулся вопрос своего файла"
        );
        assert_eq!(h.text("a.rs"), "xa\n");
    });
}

#[test]
fn hidden_disk_question_does_not_lock_the_save_question() {
    in_both_orders(FILES, |h| {
        open_three_questions(h);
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
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.menu_button();
        assert!(h.popup(AreaId::Menu));
        h.key("x");
        assert_eq!(h.text("a.rs"), "a\n", "меню держит клавиши");
        h.menu_button();
        assert!(!h.popup(AreaId::Menu), "та же кнопка закрыла и не открыла");
        h.menu_button();
        assert!(h.popup(AreaId::Menu));
        h.click(&h.text_area("a.rs"), 5, 30);
        assert!(!h.popup(AreaId::Menu));
        h.key("x");
        assert_eq!(h.text("a.rs"), "a\nx");
    });
}

#[test]
fn second_right_press_in_the_text_closes_its_menu_wherever_it_lands() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.click_at(h.at(&h.text_area("a.rs"), 5, 20), Button::Right);
        assert!(h.popup(AreaId::Menu));
        h.click_at(h.at(&h.text_area("a.rs"), 1, 5), Button::Right);
        assert!(!h.popup(AreaId::Menu));
    });
}

#[test]
fn menu_row_does_the_same_as_its_key() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        let wrap_setting = |h: &Harness| {
            h.see::<crate::texts::view::Text>(&h.path("a.rs"))
                .unwrap()
                .wraps
        };
        let point = h.at(&h.text_area("a.rs"), 0, 0);
        h.click_at(point, Button::Right);
        let menu = crate::exec::view::AreaKey::new(ComponentId::Popup, AreaId::Menu);
        h.click_label(&menu, "Переносить строки");
        let toggled_wrap = wrap_setting(h);
        assert!(toggled_wrap.is_some(), "перенос переключён");
        h.key("Alt+Z");
        assert_ne!(wrap_setting(h), toggled_wrap, "клавиша - то же действие");
        h.key("Alt+Z");
        assert_eq!(wrap_setting(h), toggled_wrap);
    });
}

#[test]
fn esc_in_the_text_closes_the_open_search_line() {
    in_both_orders(FILES, |h| {
        open_two_panes(h);
        h.key("Ctrl+F");
        h.focus_text_below("a.rs");
        h.key("Esc");
        assert!(h.see::<Prompt>(&()).is_none());
        h.key("Esc");
        assert_eq!(h.focus(), h.text_area("a.rs"), "строки нет - ничего");
    });
}

#[test]
fn f3_goes_through_the_found_from_the_text_and_from_the_line() {
    in_both_orders(&[("a.rs", "ab\n\nab ab\n")], |h| {
        h.open("a.rs", false);
        h.key("Ctrl+F");
        h.key("b");
        h.work();
        let caret_position = |h: &Harness| {
            let position = h.see::<Caret>(&h.path("a.rs")).unwrap().position;

            (position.line, position.column)
        };
        assert_eq!(
            (caret_position(h), h.focus()),
            ((0, 2), INPUT_LINE),
            "ближайшее выделено"
        );
        h.key("Shift+F3");
        h.key("F3");
        assert_eq!((caret_position(h), h.focus()), ((0, 2), INPUT_LINE));
        h.focus_text_below("a.rs");
        h.key("Down");
        h.key("F3");
        assert_eq!(
            (caret_position(h), h.focus()),
            ((2, 2), h.text_area("a.rs"))
        );
        h.key("F3");
        h.key("F3");
        assert_eq!(caret_position(h), (0, 2), "с конца - к началу");
        h.key("Shift+F3");
        assert_eq!(caret_position(h), (2, 5));
    });
}

#[test]
fn esc_drops_the_carets_before_the_search_line() {
    in_both_orders(&[("a.rs", "ab ab\n")], |h| {
        h.open("a.rs", false);
        h.key("Ctrl+F");
        h.focus_text_below("a.rs");
        h.key("Alt+J");
        h.key("Alt+J");
        h.key("x");
        assert_eq!(h.text("a.rs"), "x x\n");
        h.key("Esc");
        assert!(h.see::<Prompt>(&()).is_some(), "первый Esc - курсорам");
        h.key("y");
        assert_eq!(h.text("a.rs").matches('y').count(), 1);
        h.key("Esc");
        assert!(h.see::<Prompt>(&()).is_none());
    });
}

#[test]
fn esc_under_a_window_leaves_the_search_line() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.key("x");
        h.key("Ctrl+F");
        h.quit();
        assert!(h.popup(AreaId::Modal));
        h.key("Esc");
        assert!(!h.popup(AreaId::Modal));
        assert!(h.see::<Prompt>(&()).is_some());
        h.change_on_disk("a.rs", "с диска\n");
        assert!(h.is_visible(&h.question("a.rs")));
        h.key("Esc");
        assert!(!h.is_visible(&h.question("a.rs")));
        assert!(h.see::<Prompt>(&()).is_some());
    });
}

#[test]
fn search_line_opened_from_the_tree_returns_the_keys_to_the_text_clicked_since() {
    in_both_orders(FILES, |h| {
        h.open("a.rs", false);
        h.exec.send(ObserverProbeMsg::Tree);
        assert_eq!(
            h.focus(),
            h.text_area("a.rs"),
            "дерево клавиш само не берёт"
        );
        h.click(&TREE, 0, 0);
        assert_eq!(h.focus(), TREE);
        h.key("Ctrl+F");
        assert_eq!(h.focus(), INPUT_LINE);
        h.key("Esc");
        assert_eq!(h.focus(), TREE, "вернулись туда, откуда взяты");
        h.key("Ctrl+F");
        h.focus_text_below("a.rs");
        h.key("Ctrl+F");
        assert_eq!(h.focus(), INPUT_LINE);
        h.key("Esc");
        assert_eq!(h.focus(), h.text_area("a.rs"));
    });
}

#[test]
fn panel_selected_from_the_tree_takes_the_keys_at_once() {
    in_both_orders(FILES, |h| {
        open_two_panes(h);
        h.exec.send(ObserverProbeMsg::Tree);
        h.click(&TREE, 0, 0);
        h.key("Ctrl+2");
        assert_eq!(h.focus(), h.text_area("b.rs"));
        h.click(&TREE, 0, 0);
        h.key("Ctrl+Tab");
        assert_eq!(h.focus(), h.text_area("b.rs"), "и выбор вкладки");
    });
}

#[test]
fn ctrl_acts_pass_the_disk_question_and_its_refusal_outlives_the_owner() {
    in_both_orders(FILES, |h| {
        open_three_questions(h);
        h.key("Ctrl+S");
        assert!(
            h.see::<PendingWrite>(&h.path("a.rs")).is_some(),
            "Ctrl+S дошёл"
        );
        h.settle();
        assert_eq!(
            h.on_disk("a.rs"),
            "с диска\n",
            "чужое без ответа не затёрто"
        );
        assert_eq!(h.questions(), 3);
        h.panic_at(ComponentId::Disk, ComponentCall::OnEvent, 0);
        h.key("Ctrl+Z");
        h.assert_panicked();
        h.settle();
        h.key("Ctrl+Z");
        assert_eq!((h.text("a.rs"), h.questions()), ("xa\n".into(), 3));
        h.key("Ctrl+Tab");
        assert!(!h.is_visible(&h.question("a.rs")), "вкладка сменилась");
    });
}

#[test]
fn menu_opened_at_the_text_acts_on_it_while_the_line_has_the_keys() {
    in_both_orders(FILES, |h| {
        let choose_paste = |h: &mut Harness| {
            h.key("Down");
            h.key("Enter");
            h.work();
        };
        h.open("a.rs", false);
        h.copy_from_outside("P");
        h.key("Ctrl+F");
        h.click_at(h.at(&h.text_area("a.rs"), 5, 20), Button::Right);
        assert_eq!(h.focus(), INPUT_LINE);
        choose_paste(h);
        assert_eq!((h.text("a.rs"), h.focus()), ("a\nP".into(), INPUT_LINE));
        // Меню другой панели действует на её текст.
        h.open("b.rs", true);
        h.key("Esc");
        h.click(&h.text_area("b.rs"), 0, 0);
        h.key("y");
        h.click(&h.text_area("a.rs"), 0, 0);
        h.click_at(h.at(&h.text_area("b.rs"), 5, 5), Button::Right);
        choose_paste(h);
        assert_eq!(h.text("b.rs"), "yb\nP");
    });
}

#[test]
fn file_is_opened_and_closed_by_keys() {
    in_both_orders(FILES, |h| {
        h.open_typed("a.rs");
        h.settle();
        assert_eq!(
            (h.text("a.rs"), h.focus()),
            ("a\n".into(), h.text_area("a.rs"))
        );
        assert!(h.see::<Prompt>(&()).is_none());
        h.key("Ctrl+W");
        assert_eq!(h.text("a.rs"), "<закрыт>");
    });
}

/// Строка поиска правится как любое поле: в ней работают движение курсора, выделение, удаление,
/// отмена и мышь.
#[test]
fn search_line_is_edited_as_a_field() {
    in_both_orders(FILES, |h| {
        let prompt = |h: &Harness| h.see::<Prompt>(&()).unwrap().clone();
        h.open("a.rs", false);
        h.key("Ctrl+F");
        for character in "раз два".chars() {
            h.key(&character.to_string());
        }
        h.key("Ctrl+Backspace");
        assert_eq!(prompt(h).text, "раз ");
        h.key("Ctrl+Z");
        assert_eq!(
            (prompt(h).text.as_str(), prompt(h).caret),
            ("раз два", Some(7))
        );
        h.key("Home");
        h.key("Ctrl+Shift+Right");
        assert_eq!(prompt(h).selection, Some((0, 3)));
        h.key("x");
        assert_eq!(prompt(h).text, "x два");
        // Нажатие ставит курсор, а протяжка и двойное нажатие выделяют.
        let rows = h.rows(&INPUT_LINE);
        let left = rows.iter().find(|(_, text)| text == "x два").unwrap().0.x;
        let point_in_field = |h: &Harness, column: f64| {
            let place = crate::exec::place_of(&h.exec, &INPUT_LINE).unwrap();
            let views = h.exec.views();
            let char_width = f64::from(views.fonts().width(Face::Mono, "0", Scale::DEFAULT));

            Point {
                x: left + column * char_width + 1.0,
                y: place.y + 5.0,
            }
        };
        h.exec.press(point_in_field(h, 1.0), Button::Left);
        h.exec.move_pointer(point_in_field(h, 4.0));
        h.exec.release(point_in_field(h, 4.0), Button::Left);
        assert_eq!(prompt(h).selection, Some((1, 4)));
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        // Два быстрых нажатия в разных местах - не двойное нажатие.
        h.click_times(point_in_field(h, 1.0), Button::Left, 1);
        h.click_times(point_in_field(h, 4.0), Button::Left, 1);
        assert_eq!((prompt(h).caret, prompt(h).selection), (Some(4), None));
        h.advance_and_wake(DOUBLE_CLICK_TIME);
        h.click_times(point_in_field(h, 3.0), Button::Left, 2);
        assert_eq!(prompt(h).selection, Some((2, 5)));
        h.key("Delete");
        assert_eq!(prompt(h).text, "x ");
        assert_eq!(h.text("a.rs"), "a\n", "текст цел");
    });
}
