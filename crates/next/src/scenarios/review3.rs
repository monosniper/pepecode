//! Сценарии независимой проверки основания.

use super::{
    harness::{Harness, both, pressed},
    probes::{LIST, WitnessMsg},
};
use crate::{
    exec::{
        Part,
        input::{Button, Cursor, Input, K, Stroke},
        place_of,
        view::{AreaId, AreaRef, Point},
    },
    status::msg::StatusMsg,
};

const FILES: &[(&str, &str)] = &[
    ("a.txt", "alpha beta\nвторая\n"),
    ("b.txt", "b"),
    ("c.txt", "c"),
];

const GHOST: AreaRef = AreaRef {
    part: Part::Panes,
    area: AreaId::Ghost,
};

fn carry(h: &mut Harness, name: &str) -> Point {
    let from = h.tab(name);
    let to = Point {
        x: from.x + 40.0,
        y: from.y + 60.0,
    };
    h.exec.pointer(from);
    h.exec.press(from, Button::Left);
    h.exec.pointer(to);
    assert!(h.visible(&GHOST));

    to
}

/// Вкладку несут из правой панели, а она единственная и ушла в левую клавишей: полосы, которая
/// держала указатель, нет. main: отпускание вкладку кладёт, над окном ничего не остаётся.
#[test]
fn r01_carried_tab_does_not_hang_when_its_strip_is_gone() {
    both(FILES, |h| {
        h.open("a.txt", false);
        h.open("c.txt", true);
        let at = carry(h, "c.txt");
        h.key("Alt+Shift+Left");
        h.exec.release(at, Button::Left);
        h.wait(3000);
        assert!(!h.visible(&GHOST), "вкладка висит над окном: {}", h.tabs());
    });
}

/// Владелец узнаёт, что захвата нет, вводом, а не догадкой.
#[test]
fn r02_owner_is_told_when_the_grab_is_gone_with_its_area() {
    both(FILES, |h| {
        h.open("a.txt", false);
        h.open("c.txt", true);
        carry(h, "c.txt");
        h.key("Alt+Shift+Left");
        let told = |(area, input): &(AreaRef, Input)| {
            area.part == Part::Panes && matches!(input, Input::Cancel(_) | Input::Drop { .. })
        };
        assert!(h.exec.counts.inputs.iter().any(told));
    });
}

/// main: нажатие мимо строки файла её закрывает и срабатывает (`OUTSIDE`).
#[test]
fn r03_press_outside_closes_the_line_of_files() {
    both(FILES, |h| {
        h.open("a.txt", false);
        h.key("Ctrl+Shift+N");
        assert!(h.visible(&crate::layout::view::PROMPT));
        h.click(&h.text_area("a.txt"), 1, 2);
        assert!(!h.visible(&crate::layout::view::PROMPT));
    });
}

/// План П10: список дополнения - оверлей с `passing`, набор идёт в текст.
#[test]
fn r04_letter_passes_the_list_of_completion_to_the_text() {
    both(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(WitnessMsg::List { strokes: false });
        assert!(h.visible(&LIST));
        h.key("x");
        assert_eq!(h.text("a.txt"), "xalpha beta\nвторая\n");
    });
}

/// main: сообщение снимает команда тексту, а не любая клавиша; одиночный Ctrl
/// идёт тем же `Exec::key`.
#[test]
fn r05_key_without_an_act_leaves_the_message() {
    both(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(StatusMsg::Show("сказано".into()));
        h.key("F5");
        assert!(h.notice().is_some());
    });
}

/// design 4.1: работу с `keep` отменить нельзя.
#[test]
fn r06_kept_work_is_not_taken_off_by_its_slot() {
    both(FILES, |h| {
        h.exec.send(WitnessMsg::Keep);
        h.exec.send(WitnessMsg::Drop("хранит"));
        assert_eq!(h.start().len(), 1);
    });
}

/// main: меню у места текста, которое уехало с экрана, стоит у верха текста и берёт клавиши.
#[test]
fn r07_menu_of_a_place_off_the_screen_is_seen() {
    let long: String = (0..200).map(|line| format!("строка {line}\n")).collect();
    both(&[("a.txt", &long)], |h| {
        h.open("a.txt", false);
        let over = h.at(&h.text_area("a.txt"), 5, 5);
        h.wheel(over, 10.0);
        h.wait(3000);
        h.key("Alt+Enter");
        let menu = AreaRef {
            part: Part::Popup,
            area: AreaId::Menu,
        };
        let seen = h.visible(&menu);
        h.key("PageDown");
        h.wheel(over, -1000.0);
        h.wait(3000);
        assert!(
            seen,
            "меню не видно, клавиша ушла в текст, а сверху меню всплыло: {}",
            h.visible(&menu)
        );
    });
}

/// main: под окошком текст указателю не отвечает.
#[test]
fn r08_text_under_a_window_does_not_answer_the_pointer() {
    both(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        h.key("Ctrl+W");
        assert!(h.title().is_some());
        h.exec.counts.inputs.clear();
        // Ниже окошка, над текстом.
        let place = place_of(&h.exec, &h.text_area("a.txt")).unwrap();
        let at = Point {
            x: place.x + 150.0,
            y: place.y + place.height - 5.0,
        };
        h.exec.pointer(at);
        assert_eq!(h.exec.cursor(), Cursor::Default);
        let text = |(area, _): &(AreaRef, Input)| area.part == Part::Texts;
        assert!(!h.exec.counts.inputs.iter().any(text));
    });
}

/// Список дополнения решает по нажатию: слово и Backspace его не трогают, прочее снимает.
#[test]
fn list_is_told_what_the_passing_press_does() {
    both(FILES, |h| {
        h.open("a.txt", false);
        h.exec.send(WitnessMsg::List { strokes: false });
        let mut told = |name: &str| {
            h.exec.counts.inputs.clear();
            h.key(name);

            std::mem::take(&mut h.exec.counts.inputs)
        };
        let passed = |act, text: Option<&str>| {
            let text = text.map(str::to_owned);

            (LIST, Input::Passed { act, text })
        };
        let typed = told("x");
        assert_eq!(typed[0], passed(None, Some("x")));
        assert!(matches!(&typed[1].1, Input::Text(text) if text == "x"));
        assert_eq!(told("Backspace")[0], passed(Some(K::EditBackspace), None));
        assert_eq!(told("Home")[0].0, LIST);
        assert_eq!(told("Ctrl"), []);
        assert!(matches!(told("Down")[..], [(LIST, Input::Act(..))]));
    });
}

/// Запись сочетания берёт нажатие раньше раскладки, окошко вопроса - раньше неё.
#[test]
fn recording_takes_strokes_instead_of_acts() {
    both(FILES, |h| {
        h.open("a.txt", false);
        h.key("x");
        h.exec.send(WitnessMsg::List { strokes: true });
        h.exec.counts.inputs.clear();
        h.key("Ctrl");
        h.key("Ctrl+Z");
        h.key("Esc");
        let heard = |name: &str| {
            let stroke: Option<Stroke> = pressed(name).stroke();
            assert!(stroke.is_some());

            (LIST, Input::Stroke(stroke))
        };
        assert_eq!(h.exec.counts.inputs, [heard("Ctrl+Z"), heard("Esc")]);
        assert_eq!(h.text("a.txt"), "xalpha beta\nвторая\n");
        h.exec.send(WitnessMsg::Window);
        h.exec.counts.inputs.clear();
        h.key("Esc");
        let strokes = |(_, input): &(AreaRef, Input)| matches!(input, Input::Stroke(_));
        assert!(!h.exec.counts.inputs.iter().any(strokes));
    });
}

/// main `OUTSIDE`: строку закрывает левая кнопка мимо неё, а поиск в файле - ничто.
#[test]
fn line_is_closed_only_by_a_left_press_outside() {
    both(FILES, |h| {
        h.open("a.txt", false);
        let prompt = crate::layout::view::PROMPT;
        let text = h.text_area("a.txt");
        h.key("Ctrl+Shift+N");
        h.press(h.at(&text, 1, 2), Button::Right);
        h.key("Esc");
        assert!(h.visible(&prompt), "правая кнопка");
        h.press(h.at(&text, 1, 2), Button::Right);
        let menu = AreaRef::new(Part::Popup, AreaId::Menu);
        let place = place_of(&h.exec, &menu).unwrap();
        let row = Point {
            x: place.x + 20.0,
            y: place.y + 20.0,
        };
        h.press(row, Button::Left);
        assert!(h.visible(&prompt), "строка меню");
        let place = place_of(&h.exec, &prompt).unwrap();
        let own = Point {
            x: place.x + 5.0,
            y: place.y + 5.0,
        };
        h.press(own, Button::Left);
        assert!(h.visible(&prompt), "она сама");
        h.key("Esc");
        h.key("Ctrl+F");
        h.click(&text, 1, 2);
        assert!(h.visible(&prompt), "поиск в файле");
    });
}

/// Масштаб вокруг точки: колесо и щипок говорят, где указатель.
#[test]
fn wheel_and_pinch_tell_where_the_pointer_is() {
    both(FILES, |h| {
        h.open("a.txt", false);
        let over = h.at(&h.text_area("a.txt"), 1, 2);
        h.exec.pointer(over);
        h.exec.counts.inputs.clear();
        h.wheel(over, 1.0);
        h.exec.pinch(0.1, winit::event::TouchPhase::Moved);
        let at = h
            .exec
            .counts
            .inputs
            .iter()
            .filter_map(|(_, input)| match input {
                Input::Wheel { at, .. } | Input::Pinch { at, .. } => Some(*at),
                _ => None,
            });
        assert_eq!(at.collect::<Vec<_>>(), [over, over]);
    });
}
