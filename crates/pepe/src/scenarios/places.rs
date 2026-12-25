//! Где что нарисовано: плавная прокрутка, меню у места текста, один текст в двух местах сразу и
//! указатель, под которым меняется кадр.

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

/// Двести строк с их номерами: "0", "1" и так далее.
fn numbered_lines() -> String {
    (0..200).map(|line| format!("{line}\n")).collect()
}

/// Прямоугольник и текст первого нарисованного ряда `a.rs`.
fn first_row(h: &Harness) -> (Rect, String) {
    let area = h.text_area("a.rs");

    h.rows(&area).first().expect("пустой экран").clone()
}

fn text_top(h: &Harness) -> f64 {
    h.see::<Viewport>(&h.path("a.rs")).unwrap().top
}

/// Крутит колесо над `a.rs` на `clicks` щелчков.
fn scroll(h: &mut Harness, clicks: f32) {
    let point = h.at(&h.text_area("a.rs"), 10, 20);
    h.wheel(point, clicks);
}

/// Проверяет, что текст нарисован с того же верха, который опубликован.
fn assert_drawn_at_top(h: &Harness) {
    let (rect, text) = first_row(h);
    assert_eq!(
        (rect.y, text),
        (h.area_y("a.rs"), (text_top(h) as usize).to_string())
    );
}

#[test]
fn file_shortened_after_the_animation_is_drawn_from_its_top() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        scroll(h, 33.0);
        h.wait(1000);
        assert_drawn_at_top(h);
        h.change_on_disk("a.rs", "0\n1\n2\n");
        assert!(text_top(h) < 4.0);
        assert_eq!(first_row(h).0.y, h.area_y("a.rs"));
    });
}

#[test]
fn file_shortened_in_the_middle_of_the_animation_is_never_an_empty_screen() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        scroll(h, 33.0);
        h.wait(1000);
        scroll(h, -30.0);
        h.wait(20);
        h.change_on_disk("a.rs", "0\n1\n2\n");
        for _ in 0..10 {
            first_row(h);
            h.wait(20);
        }
        assert_eq!(first_row(h).0.y, h.area_y("a.rs"));
    });
}

#[test]
fn edit_in_the_middle_of_the_animation_stops_it_where_it_is_drawn() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        scroll(h, 3.0);
        h.wait(30);
        let row_before_press = first_row(h);
        assert!(
            text_top(h) > row_before_press.1.parse::<f64>().unwrap() + 1.0,
            "едет"
        );
        // Нажатие в тексте останавливает плавную прокрутку, и набор её не возобновляет.
        let point = h.at(&h.text_area("a.rs"), 5, 0);
        h.exec.press(point, crate::exec::input::Button::Left);
        assert_eq!(first_row(h), row_before_press);
        h.key("x");
        assert_eq!(first_row(h), row_before_press);
        h.wait(1000);
        assert_eq!(first_row(h), row_before_press);
    });
}

#[test]
fn last_frame_of_the_animation_shows_its_end() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        // Без фокуса курсор не мигает: все кадры - прокрутки.
        h.focus_window(false);
        h.open("a.rs", false);
        scroll(h, 3.0);
        h.wait(80);
        assert_ne!(first_row(h).1, "9");
        h.wait(500);
        assert_drawn_at_top(h);
        let frame_count = h.exec.frame_count();
        h.wait(500);
        assert_eq!(h.exec.frame_count(), frame_count, "дальше кадров нет");
    });
}

#[test]
fn wheel_over_another_text_stops_the_former_animation() {
    in_both_orders(
        &[("a.rs", &numbered_lines()), ("b.rs", &numbered_lines())],
        |h| {
            h.open("a.rs", false);
            h.open("b.rs", true);
            scroll(h, 3.0);
            h.wait(30);
            let initial_row = first_row(h);
            let other_text_point = h.at(&h.text_area("b.rs"), 3, 3);
            h.wheel(other_text_point, 3.0);
            assert_eq!(first_row(h), initial_row);
            h.wait(60);
            assert_eq!(first_row(h), initial_row);
        },
    );
}

/// Открывает меню у курсора в строке 11, когда текст прокручен до строки 6.
fn open_menu_at_line(h: &mut Harness) {
    h.open("a.rs", false);
    scroll(h, 2.0);
    h.wait(1000);
    h.click(&h.text_area("a.rs"), 5, 0);
    h.key("x");
    h.menu_at_caret("a.rs");
    assert!(h.popup(AreaId::Menu));
}

/// Расстояние от верха меню до верха его первой подписи.
const LABEL_OFFSET: f64 = 8.0;

/// Прямоугольник нарисованного меню; проверяет, что строка курсора стоит прямо над ним.
fn menu_place(h: &Harness) -> Rect {
    let menu = h.rows(&MENU).first().expect("меню нет").0;
    let area = h.text_area("a.rs");
    let rows = h.rows(&area);
    let (line_rect, _) = rows
        .iter()
        .find(|(_, text)| text == "x11")
        .expect("строки нет");
    assert!(
        (menu.y - line_rect.y - ROW_HEIGHT - LABEL_OFFSET).abs() < 1e-6,
        "{menu:?} {line_rect:?}"
    );

    crate::exec::place_of(&h.exec, &MENU).unwrap()
}

/// Верх прокрученного текста бывает не на целой точке, но меню держится у своей строки точно.
#[test]
fn menu_keeps_to_its_line_to_a_point() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.exec.window(WindowView {
            scale: 1.25,
            ..harness::window(WIDTH, 2.0 * HEIGHT)
        });
        h.open("a.rs", false);
        let point = h.at(&h.text_area("a.rs"), 2, 30);
        // Сдвиг - 61,5 точки: ряды и окошко должны округляться в одну сторону.
        h.touch(point, Some((0.0, -41.0)));
        h.click(&h.text_area("a.rs"), 8, 0);
        h.menu_at_caret("a.rs");
        let distance_to_line = |h: &Harness| {
            let menu = h.rows(&MENU)[0].0.y;
            let position = h.see::<Caret>(&h.path("a.rs")).unwrap().position;
            let rows = h.rows(&h.text_area("a.rs"));
            let row = rows.iter().find(|row| row.1 == position.line.to_string());

            menu - row.expect("строки нет").0.y
        };
        assert_eq!(distance_to_line(h), 1.25 * (ROW_HEIGHT + LABEL_OFFSET));
        h.wheel(point, 1.0);
        let menu_top = |h: &Harness| h.rows(&MENU)[0].0.y;
        let initial_top = menu_top(h);
        for _ in 0..40 {
            h.advance_and_wake(Duration::from_millis(7));
            assert_eq!(distance_to_line(h), 1.25 * (ROW_HEIGHT + LABEL_OFFSET));
        }
        assert!(menu_top(h) < initial_top - 50.0, "меню ехало");
    });
}

#[test]
fn menu_at_the_text_rides_with_its_line_and_is_pressed_where_it_is_drawn() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        open_menu_at_line(h);
        let initial_place = menu_place(h);
        scroll(h, 1.0);
        for _ in 0..8 {
            menu_place(h);
            h.wait(40);
        }
        let scrolled_place = menu_place(h);
        assert!((initial_place.y - scrolled_place.y - 3.0 * ROW_HEIGHT).abs() < 1e-6);

        scroll(h, -1.0);
        h.wait(20);
        let place = menu_place(h);
        assert!(place.y < initial_place.y - ROW_HEIGHT, "ещё едет");
        h.click_label(&MENU, "Отменить");
        assert!(!h.popup(AreaId::Menu));
        assert_eq!(h.text("a.rs"), numbered_lines());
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
        let cancel_button = h.label(&MODAL, t(UiText::Dismiss));
        h.key("Esc");
        h.exec.move_pointer(cancel_button);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        h.quit();
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Pointer);
        h.key("Esc");
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
    });
}

#[test]
fn pointer_is_rechecked_on_every_frame_of_the_animation() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        open_menu_at_line(h);
        let menu = menu_place(h);
        let point = Point {
            x: menu.x + 1.0,
            y: menu.y + menu.height + 30.0,
        };
        // Меню наезжает на неподвижный указатель.
        h.wheel(point, -1.0);
        assert_eq!(h.exec.cursor_icon(), CursorIcon::Text);
        let mut cursor_icons = Vec::new();
        for _ in 0..9 {
            let menu = menu_place(h);
            // Внутри меню строки начинаются после отступа сверху и кончаются до отступа снизу.
            let is_on_row = [-4.0, 4.0].iter().all(|offset| {
                menu.contains(Point {
                    y: point.y + offset,
                    ..point
                })
            });
            let expected = if is_on_row {
                CursorIcon::Pointer
            } else if menu.contains(point) {
                CursorIcon::Default
            } else {
                CursorIcon::Text
            };
            assert_eq!(h.exec.cursor_icon(), expected, "{menu:?}");
            cursor_icons.push(expected);
            h.wait(20);
        }
        assert!(
            cursor_icons.contains(&CursorIcon::Text) && cursor_icons.contains(&CursorIcon::Pointer)
        );
    });
}

#[test]
fn targets_of_one_area_get_leave_and_enter() {
    in_both_orders(&[], |h| {
        let title_point = |x| Point {
            x,
            y: TITLE_BUTTON_Y,
        };
        h.exec.move_pointer(title_point(5.0));
        h.exec.counts = Default::default();
        h.exec.move_pointer(title_point(6.0));
        let crossings = |h: &Harness| -> Vec<Input> {
            let is_crossing = |it: &Input| matches!(it, Input::Enter(_) | Input::Leave(_));
            let background_inputs = h
                .exec
                .counts
                .inputs
                .iter()
                .filter(|(area, _)| *area == WINDOW_BACKGROUND);

            background_inputs
                .map(|(_, it)| it.clone())
                .filter(is_crossing)
                .collect()
        };
        assert_eq!(crossings(h), [], "цель та же");
        h.exec.move_pointer(title_point(WIDTH - 16.0));
        assert_eq!(
            crossings(h),
            [
                Input::Leave(HitSpot::MenuButton),
                Input::Enter(HitSpot::CloseButton)
            ]
        );
    });
}

#[test]
fn text_with_two_places_is_laid_by_the_one_above_and_drawn_in_both() {
    let long_line = "слово ".repeat(8);
    in_both_orders(&[("a.rs", &long_line), ("b.rs", &long_line)], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.rs", false);
        let area = h.text_area("a.rs");
        let row_count = |h: &Harness, name: &str| {
            let path = h.path(name);

            h.see::<Viewport>(&path).unwrap().rows.len()
        };
        assert_eq!(row_count(h, "a.rs"), 1);
        h.peek("a.rs");
        h.settle();
        assert_eq!(row_count(h, "a.rs"), 3, "перенос по предпросмотру");
        let drawn_lists: Vec<_> = h.exec.drawn(&area).map(harness::lines).collect();
        assert_eq!(drawn_lists.len(), 2);
        assert!(drawn_lists.iter().all(|list| !list.is_empty()));
        assert_ne!(drawn_lists[0][0].0, drawn_lists[1][0].0);
        assert_eq!(h.focus(), INPUT_LINE);

        // Нажатие в предпросмотре считает ряды по его переносам и отдаёт фокус тексту в нём.
        h.click(&area, 1, 2);
        let column = h.see::<Caret>(&h.path("a.rs")).unwrap().position.column;
        assert!(column > 20, "{column}");
        assert_eq!(h.focus(), area);
        h.key("Esc");
        assert!(!h.is_visible(&INPUT_LINE));
        assert_eq!((row_count(h, "a.rs"), h.focus()), (1, area.clone()));
        assert_eq!(h.exec.drawn(&area).count(), 1);

        // У `b.rs` нет вкладки, и он показан только в предпросмотре.
        h.peek("b.rs");
        h.settle();
        assert_eq!(row_count(h, "b.rs"), 3);
        assert_eq!(h.exec.drawn(&h.text_area("b.rs")).count(), 1);
        let active_file = h.see::<ShownFiles>(&()).unwrap().active().cloned();
        assert_eq!(active_file, Some(h.path("a.rs")));
        h.key("Esc");
        assert!(!h.is_visible(&h.text_area("b.rs")));
        h.advance_and_wake(Duration::ZERO);
    });
}
