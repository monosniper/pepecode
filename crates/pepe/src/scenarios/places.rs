//! Места: плавная прокрутка, окошко поверх у места текста, два места одного текста,
//! наведение на кадре.

use std::time::Duration;

use pepe_ui::text::{UiText, t};

use super::harness::{self, HEIGHT, Harness, ROW_HEIGHT, TITLE_BUTTON_Y, WIDTH, in_both_orders};
use crate::{
    exec::{
        ComponentId,
        input::{CursorIcon, HitSpot, Input},
        view::{AreaId, AreaKey, Point, Rect, WindowView},
    },
    layout::view::WINDOW_BACKGROUND,
    panes::view::ShownFiles,
    search::view::INPUT_LINE,
    texts::view::{Caret, Viewport},
};

const MENU: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Menu,
};

const MODAL: AreaKey = AreaKey {
    component: ComponentId::Popup,
    area: AreaId::Modal,
};

/// Двести строк "0", "1", ...
fn lines() -> String {
    (0..200).map(|at| format!("{at}\n")).collect()
}

/// Первый нарисованный ряд текста `a.rs`.
fn first(h: &Harness) -> (Rect, String) {
    let area = h.text_area("a.rs");

    h.rows(&area).first().expect("пустой экран").clone()
}

fn top(h: &Harness) -> f64 {
    h.see::<Viewport>(&h.path("a.rs")).unwrap().top
}

/// Колесо, `clicks` щелчков.
fn scroll(h: &mut Harness, clicks: f32) {
    let at = h.at(&h.text_area("a.rs"), 10, 20);
    h.wheel(at, clicks);
}

/// Нарисованный верх - опубликованный.
fn settled(h: &Harness) {
    let (rect, text) = first(h);
    assert_eq!(
        (rect.y, text),
        (h.top("a.rs"), (top(h) as usize).to_string())
    );
}

#[test]
fn file_shortened_after_the_animation_is_drawn_from_its_top() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        scroll(h, 33.0);
        h.wait(1000);
        settled(h);
        h.change_on_disk("a.rs", "0\n1\n2\n");
        assert!(top(h) < 4.0);
        assert_eq!(first(h).0.y, h.top("a.rs"));
    });
}

#[test]
fn file_shortened_in_the_middle_of_the_animation_is_never_an_empty_screen() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        scroll(h, 33.0);
        h.wait(1000);
        scroll(h, -30.0);
        h.wait(20);
        h.change_on_disk("a.rs", "0\n1\n2\n");
        for _ in 0..10 {
            first(h);
            h.wait(20);
        }
        assert_eq!(first(h).0.y, h.top("a.rs"));
    });
}

#[test]
fn edit_in_the_middle_of_the_animation_stops_it_where_it_is_drawn() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        scroll(h, 3.0);
        h.wait(30);
        let before = first(h);
        assert!(top(h) > before.1.parse::<f64>().unwrap() + 1.0, "едет");
        // Нажатие в видимом тексте останавливает плавную прокрутку, набор её не возобновляет.
        let at = h.at(&h.text_area("a.rs"), 5, 0);
        h.exec.press(at, crate::exec::input::Button::Left);
        assert_eq!(first(h), before);
        h.key("x");
        assert_eq!(first(h), before);
        h.wait(1000);
        assert_eq!(first(h), before);
    });
}

#[test]
fn last_frame_of_the_animation_shows_its_end() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        scroll(h, 3.0);
        h.wait(80);
        assert_ne!(first(h).1, "9");
        h.wait(500);
        settled(h);
        let frames = h.exec.frame_count();
        h.wait(500);
        assert_eq!(h.exec.frame_count(), frames, "дальше кадров нет");
    });
}

#[test]
fn wheel_over_another_text_stops_the_former_animation() {
    in_both_orders(&[("a.rs", &lines()), ("b.rs", &lines())], |h| {
        h.open("a.rs", false);
        h.open("b.rs", true);
        scroll(h, 3.0);
        h.wait(30);
        let before = first(h);
        let other = h.at(&h.text_area("b.rs"), 3, 3);
        h.wheel(other, 3.0);
        assert_eq!(first(h), before);
        h.wait(60);
        assert_eq!(first(h), before);
    });
}

/// Меню у курсора на строке 11, верх текста - 6.
fn menu_at_the_caret(h: &mut Harness) {
    h.open("a.rs", false);
    scroll(h, 2.0);
    h.wait(1000);
    h.click(&h.text_area("a.rs"), 5, 0);
    h.key("x");
    h.menu_at_caret("a.rs");
    assert!(h.popup(AreaId::Menu));
}

/// От верха меню до первой подписи.
const TOP: f64 = 8.0;

/// Нарисованное меню; строка курсора - прямо над ним.
fn menu_by_its_line(h: &Harness) -> Rect {
    let menu = h.rows(&MENU).first().expect("меню нет").0;
    let area = h.text_area("a.rs");
    let rows = h.rows(&area);
    let (line, _) = rows
        .iter()
        .find(|(_, text)| text == "x11")
        .expect("строки нет");
    assert!(
        (menu.y - line.y - ROW_HEIGHT - TOP).abs() < 1e-6,
        "{menu:?} {line:?}"
    );

    crate::exec::place_of(&h.exec, &MENU).unwrap()
}

/// Верх текста и его плавная прокрутка - не на целых точках.
#[test]
fn menu_keeps_to_its_line_to_a_point() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.exec.window(WindowView {
            scale: 1.25,
            ..harness::window(WIDTH, 2.0 * HEIGHT)
        });
        h.open("a.rs", false);
        let at = h.at(&h.text_area("a.rs"), 2, 30);
        // 61,5 точки: ряды и окошко округляются в одну сторону.
        h.touch(at, Some((0.0, -41.0)));
        h.click(&h.text_area("a.rs"), 8, 0);
        h.menu_at_caret("a.rs");
        let together = |h: &Harness| {
            let menu = h.rows(&MENU)[0].0.y;
            let position = h.see::<Caret>(&h.path("a.rs")).unwrap().position;
            let rows = h.rows(&h.text_area("a.rs"));
            let row = rows.iter().find(|row| row.1 == position.line.to_string());

            menu - row.expect("строки нет").0.y
        };
        assert_eq!(together(h), 1.25 * (ROW_HEIGHT + TOP));
        h.wheel(at, 1.0);
        let top = |h: &Harness| h.rows(&MENU)[0].0.y;
        let start = top(h);
        for _ in 0..40 {
            h.advance_and_wake(Duration::from_millis(7));
            assert_eq!(together(h), 1.25 * (ROW_HEIGHT + TOP));
        }
        assert!(top(h) < start - 50.0, "меню ехало");
    });
}

#[test]
fn menu_at_the_text_rides_with_its_line_and_is_pressed_where_it_is_drawn() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        menu_at_the_caret(h);
        let before = menu_by_its_line(h);
        scroll(h, 1.0);
        for _ in 0..8 {
            menu_by_its_line(h);
            h.wait(40);
        }
        let after = menu_by_its_line(h);
        assert!((before.y - after.y - 3.0 * ROW_HEIGHT).abs() < 1e-6);

        scroll(h, -1.0);
        h.wait(20);
        let menu = menu_by_its_line(h);
        assert!(menu.y < before.y - ROW_HEIGHT, "ещё едет");
        h.click_label(&MENU, "Отменить");
        assert!(!h.popup(AreaId::Menu));
        assert_eq!(h.text("a.rs"), lines());
    });
}

#[test]
fn pointer_is_rechecked_when_a_window_opens_under_it() {
    in_both_orders(&[("a.rs", "a\n")], |h| {
        h.open("a.rs", false);
        h.key("x");
        h.exec.move_pointer(Point {
            x: WIDTH / 2.0,
            y: HEIGHT / 2.0 + 1.0,
        });
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        h.quit();
        let button = h.label(&MODAL, t(UiText::Cancel));
        h.key("Esc");
        h.exec.move_pointer(button);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        h.quit();
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.key("Esc");
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
    });
}

#[test]
fn pointer_is_rechecked_on_every_frame_of_the_animation() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        menu_at_the_caret(h);
        let menu = menu_by_its_line(h);
        let at = Point {
            x: menu.x + 1.0,
            y: menu.y + menu.height + 30.0,
        };
        // Меню наезжает на неподвижный указатель.
        h.wheel(at, -1.0);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        let mut seen = Vec::new();
        for _ in 0..9 {
            let menu = menu_by_its_line(h);
            // Строки - внутри отступа сверху и снизу.
            let inside = [-4.0, 4.0]
                .iter()
                .all(|by| menu.contains(Point { y: at.y + by, ..at }));
            let expected = if inside {
                CursorIcon::Pointer
            } else if menu.contains(at) {
                CursorIcon::Default
            } else {
                CursorIcon::Text
            };
            assert_eq!(h.exec.cursor_icon(), expected, "{menu:?}");
            seen.push(expected);
            h.wait(20);
        }
        assert!(seen.contains(&CursorIcon::Text) && seen.contains(&CursorIcon::Pointer));
    });
}

#[test]
fn targets_of_one_area_get_leave_and_enter() {
    in_both_orders(&[], |h| {
        let frame = |x| Point {
            x,
            y: TITLE_BUTTON_Y,
        };
        h.exec.move_pointer(frame(5.0));
        h.exec.counts = Default::default();
        h.exec.move_pointer(frame(6.0));
        let inputs = |h: &Harness| -> Vec<Input> {
            let edge = |it: &Input| matches!(it, Input::Enter(_) | Input::Leave(_));
            let of = h
                .exec
                .counts
                .inputs
                .iter()
                .filter(|(area, _)| *area == WINDOW_BACKGROUND);

            of.map(|(_, it)| it.clone()).filter(edge).collect()
        };
        assert_eq!(inputs(h), [], "цель та же");
        h.exec.move_pointer(frame(WIDTH - 16.0));
        assert_eq!(
            inputs(h),
            [
                Input::Leave(HitSpot::MenuButton),
                Input::Enter(HitSpot::CloseButton)
            ]
        );
    });
}

#[test]
fn text_with_two_places_is_laid_by_the_one_above_and_drawn_in_both() {
    let long = "слово ".repeat(8);
    in_both_orders(&[("a.rs", &long), ("b.rs", &long)], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.rs", false);
        let area = h.text_area("a.rs");
        let rows = |h: &Harness, name: &str| {
            let path = h.path(name);

            h.see::<Viewport>(&path).unwrap().rows.len()
        };
        assert_eq!(rows(h, "a.rs"), 1);
        h.peek("a.rs");
        h.settle();
        assert_eq!(rows(h, "a.rs"), 3, "перенос по предпросмотру");
        let drawn: Vec<_> = h.exec.drawn(&area).map(harness::lines).collect();
        assert_eq!(drawn.len(), 2);
        assert!(drawn.iter().all(|list| !list.is_empty()));
        assert_ne!(drawn[0][0].0, drawn[1][0].0);
        assert_eq!(h.focus(), INPUT_LINE);

        // Нажатие в предпросмотре - по его переносу, фокус - у текста в нём.
        h.click(&area, 1, 2);
        let column = h.see::<Caret>(&h.path("a.rs")).unwrap().position.column;
        assert!(column > 20, "{column}");
        assert_eq!(h.focus(), area);
        h.key("Esc");
        assert!(!h.visible(&INPUT_LINE));
        assert_eq!((rows(h, "a.rs"), h.focus()), (1, area.clone()));
        assert_eq!(h.exec.drawn(&area).count(), 1);

        // Файла нет во вкладке панели: показан только в предпросмотре.
        h.peek("b.rs");
        h.settle();
        assert_eq!(rows(h, "b.rs"), 3);
        assert_eq!(h.exec.drawn(&h.text_area("b.rs")).count(), 1);
        let shown = h.see::<ShownFiles>(&()).unwrap().active().cloned();
        assert_eq!(shown, Some(h.path("a.rs")));
        h.key("Esc");
        assert!(!h.visible(&h.text_area("b.rs")));
        h.advance_and_wake(Duration::ZERO);
    });
}
