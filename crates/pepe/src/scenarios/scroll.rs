//! Сценарии прокрутки текста: колесо, тачпад, предел прокрутки, показ курсора, полоса прокрутки,
//! меню рядом с текстом.

use super::{
    harness::{Harness, ROW_HEIGHT, in_both_orders},
    vcs::both_repo,
};
use crate::{
    exec::{ComponentId, place_of, view::Point},
    texts::view::{Caret, LineGaps, Viewport},
};
use pepe_lib::editor::scroll::{
    BAR_FADE, BAR_VISIBLE_TIME, INERTIA_DECAY, NOTCH_DECAY, VELOCITY_DECAY,
};

const LINE_COUNT: usize = 200;

fn numbered_lines() -> String {
    let numbered_lines: Vec<String> = (0..LINE_COUNT).map(|number| number.to_string()).collect();

    numbered_lines.join("\n")
}

/// Верх текста `name`, который нарисован сейчас, в рядах.
fn drawn_top(h: &Harness, name: &str) -> f64 {
    let rows = h.rows(&h.text_area(name));
    let (rect, text) = rows.first().expect("область не нарисована");

    text.parse::<f64>().expect("номер ряда") + (h.area_y(name) - rect.y) / ROW_HEIGHT
}

/// Проверяет, что значения в рядах различаются меньше чем на точку экрана.
fn assert_near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1.0 / ROW_HEIGHT,
        "{actual} {expected}"
    );
}

fn pointer_over(h: &Harness, name: &str) -> Point {
    h.at(&h.text_area(name), 3, 3)
}

fn scroll_position(h: &Harness, name: &str) -> (f64, f64) {
    let viewport = h.see::<Viewport>(&h.path(name)).unwrap();

    (viewport.top, viewport.left)
}

fn area_height(h: &Harness, name: &str) -> f64 {
    place_of(&h.exec, &h.text_area(name)).unwrap().height
}

/// Самый нижний верх текста: под последним рядом меньше ряда пустого места.
fn last_top(h: &Harness, name: &str) -> f64 {
    let rows = h.see::<Viewport>(&h.path(name)).unwrap().total as f64;

    rows - (area_height(h, name) / ROW_HEIGHT).floor()
}

fn decay_factor(ms: f64, decay: f64) -> f64 {
    (-ms / 1000.0 / decay).exp()
}

/// Доля пути после щелчков колеса, которая осталась через `ms` миллисекунд.
fn remaining_share(ms: f64) -> f64 {
    decay_factor(ms, NOTCH_DECAY)
}

#[test]
fn clicks_add_up_and_the_way_fades() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        let point = pointer_over(h, "a.rs");
        h.wheel(point, 3.0);
        assert_near(drawn_top(h, "a.rs"), 0.0);
        h.wait(16);
        let first_remainder = 9.0 * remaining_share(16.0);
        assert_near(drawn_top(h, "a.rs"), 9.0 - first_remainder);
        h.wheel(point, 2.0);
        assert_near(drawn_top(h, "a.rs"), 9.0 - first_remainder);
        h.wait(20);
        assert_near(
            drawn_top(h, "a.rs"),
            15.0 - (first_remainder + 6.0) * remaining_share(20.0),
        );
        h.wait(1000);
        assert_near(drawn_top(h, "a.rs"), 15.0);
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().position.line, 0);
    });
}

#[test]
fn fingers_move_at_once_and_their_speed_fades() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        let point = pointer_over(h, "a.rs");
        h.touch(point, Some((0.0, -40.0)));
        assert_near(drawn_top(h, "a.rs"), 3.0);
        h.wait(8);
        h.touch(point, None);
        // Скорость складывается из недавних движений, которые гаснут за `VELOCITY_DECAY`, а сама
        // инерция гаснет за `INERTIA_DECAY`.
        let inertia_distance =
            3.0 * decay_factor(8.0, VELOCITY_DECAY) / VELOCITY_DECAY * INERTIA_DECAY;
        assert_near(scroll_position(h, "a.rs").0, 3.0 + inertia_distance);
        h.wait(100);
        assert_near(
            drawn_top(h, "a.rs"),
            3.0 + inertia_distance * (1.0 - decay_factor(100.0, INERTIA_DECAY)),
        );
        h.wheel(point, -1.0);
        h.wait(3000);
        let stopped_top = 3.0 + inertia_distance * (1.0 - decay_factor(100.0, INERTIA_DECAY)) - 3.0;
        assert_near(drawn_top(h, "a.rs"), stopped_top);

        // Пальцы стояли на месте перед отрывом, поэтому инерции нет.
        h.touch(point, Some((0.0, -40.0)));
        h.wait(400);
        h.touch(point, None);
        h.wait(1000);
        assert_near(drawn_top(h, "a.rs"), stopped_top + 3.0);
    });
}

#[test]
fn fingers_stop_the_wheel_where_it_is_drawn() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        let point = pointer_over(h, "a.rs");
        h.wheel(point, 3.0);
        h.wait(16);
        let stopped_top = drawn_top(h, "a.rs");
        h.touch(point, Some((0.0, -40.0)));
        assert_near(drawn_top(h, "a.rs"), stopped_top + 3.0);
        h.wait(500);
        assert_near(drawn_top(h, "a.rs"), stopped_top + 3.0);
    });
}

/// Текст, который помещается целиком, не прокручивается; а тот, что стоял у конца, остаётся
/// заполненным, когда окно выросло и когда в нём удалили строки.
#[test]
fn window_under_the_last_line_is_never_empty() {
    in_both_orders(&[("a.rs", &numbered_lines()), ("b.rs", "0\n1\n2")], |h| {
        h.open("b.rs", false);
        h.wheel(pointer_over(h, "b.rs"), 100.0);
        h.wait(1000);
        assert_eq!(scroll_position(h, "b.rs").0, 0.0);
        h.open("a.rs", false);
        h.wheel(pointer_over(h, "a.rs"), 100.0);
        h.wait(1000);
        assert_near(drawn_top(h, "a.rs"), last_top(h, "a.rs"));
        let height = area_height(h, "a.rs");
        h.resize(900.0, 900.0);
        h.settle();
        assert!(area_height(h, "a.rs") > height);
        assert_near(drawn_top(h, "a.rs"), last_top(h, "a.rs"));
        h.key("Ctrl+End");
        for _ in 0..4 {
            h.key("Shift+Up");
        }
        h.key("Delete");
        assert_near(drawn_top(h, "a.rs"), last_top(h, "a.rs"));
        h.key("Ctrl+A");
        h.key("Delete");
        assert_eq!(scroll_position(h, "a.rs").0, 0.0);
    });
}

/// Плавная прокрутка доходит до предела с той же скоростью, что и без него, и останавливается.
#[test]
fn animation_hits_the_end_of_the_file() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        let point = pointer_over(h, "a.rs");
        let last_top = last_top(h, "a.rs");
        h.wheel(point, 100.0);
        assert_near(scroll_position(h, "a.rs").0, last_top);
        h.wait(20);
        assert_near(drawn_top(h, "a.rs"), 300.0 * (1.0 - remaining_share(20.0)));
        h.wait(60);
        assert_near(drawn_top(h, "a.rs"), last_top);
        // После упора в предел непройденного пути не осталось, поэтому назад текст прокручивается
        // сразу.
        h.wheel(point, -1.0);
        h.wait(16);
        assert_near(
            drawn_top(h, "a.rs"),
            last_top - 3.0 * (1.0 - remaining_share(16.0)),
        );
        h.wheel(point, -100.0);
        h.wait(1000);
        assert_near(drawn_top(h, "a.rs"), 0.0);
        h.wheel(point, -1.0);
        h.wait(16);
        assert_near(drawn_top(h, "a.rs"), 0.0);
    });
}

#[test]
fn wheel_rolls_the_shown_text_only() {
    in_both_orders(
        &[("a.rs", &numbered_lines()), ("b.rs", &numbered_lines())],
        |h| {
            // Без фокуса курсор не мигает: все сроки и кадры - прокрутки и полосы.
            h.focus_window(false);
            h.open("a.rs", false);
            h.wheel(pointer_over(h, "a.rs"), 3.0);
            h.wait(16);
            let stopped_top = drawn_top(h, "a.rs");
            h.open("b.rs", false);
            assert!(
                h.exec
                    .sleep_until_except(Some(crate::exec::ComponentId::Session))
                    .is_none(),
                "скрытый текст не едет и полосы у него нет"
            );
            h.wheel(pointer_over(h, "b.rs"), 4.0);
            h.wait(1000);
            assert_near(scroll_position(h, "a.rs").0, stopped_top);
            assert_near(scroll_position(h, "b.rs").0, 12.0);
            h.open("a.rs", false);
            assert_near(drawn_top(h, "a.rs"), stopped_top);
        },
    );
}

#[test]
fn typing_stops_the_animation_and_shows_the_caret_at_once() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        h.wheel(pointer_over(h, "a.rs"), 10.0);
        h.wait(1000);
        h.wheel(pointer_over(h, "a.rs"), 10.0);
        h.wait(16);
        h.key("x");
        let first_row = h.rows(&h.text_area("a.rs"))[0].clone();
        assert_eq!(
            (first_row.0.y, first_row.1.as_str()),
            (h.area_y("a.rs"), "x0")
        );
        h.wait(1000);
        assert_near(scroll_position(h, "a.rs").0, 0.0);
    });
}

/// Набор и любая команда тексту останавливают плавную прокрутку там, где текст нарисован, даже если
/// курсор виден.
#[test]
fn typing_stops_the_animation_where_it_is_drawn() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        h.click(&h.text_area("a.rs"), 5, 0);
        h.wheel(pointer_over(h, "a.rs"), 1.0);
        h.wait(16);
        let stopped_top = drawn_top(h, "a.rs");
        assert!(stopped_top > 0.0 && stopped_top < 3.0, "{stopped_top}");
        h.key("x");
        h.wait(1000);
        assert_near(drawn_top(h, "a.rs"), stopped_top);
        // Команда, которая не показывает курсор, плавную прокрутку тоже прерывает.
        h.wheel(pointer_over(h, "a.rs"), 1.0);
        h.wait(16);
        let stopped_top = drawn_top(h, "a.rs");
        h.key("Ctrl+A");
        h.wait(1000);
        assert_near(drawn_top(h, "a.rs"), stopped_top);
    });
}

/// Курсор стоит в одном из рядов перенесённой строки: прокрутка показывает именно этот ряд,
/// последним из `row_count` рядов экрана.
#[test]
fn caret_in_a_wrapped_line_is_shown_by_its_row() {
    let long_text = format!("{}\n{}", "слово ".repeat(2000), numbered_lines());
    in_both_orders(&[("a.rs", &long_text)], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.rs", false);
        let path = h.path("a.rs");
        let rows = h.see::<Viewport>(&path).unwrap().rows.clone();
        assert!(rows.iter().all(|row| row.line == 0), "одна строка на экран");
        for _ in 0..40 {
            h.key("Down");
        }
        let viewport = h.see::<Viewport>(&path).unwrap();
        let position = h.see::<Caret>(&path).unwrap().position;
        let area_place = crate::exec::place_of(&h.exec, &h.text_area("a.rs")).unwrap();
        let row_count = (area_place.height / ROW_HEIGHT).floor();
        assert!(position.line == 0 && position.column > 0);
        assert_near(viewport.top, 41.0 - row_count);
        let caret_point = viewport.find((0, position.column)).expect("курсор виден");
        assert_eq!(caret_point.y, (row_count - 1.0) * ROW_HEIGHT);
    });
}

#[test]
fn page_scrolls_with_the_caret() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        let area_place = crate::exec::place_of(&h.exec, &h.text_area("a.rs")).unwrap();
        let row_count = (area_place.height / ROW_HEIGHT).floor();
        h.key("PageDown");
        assert_near(scroll_position(h, "a.rs").0, row_count);
        assert_near(drawn_top(h, "a.rs"), 0.0);
        h.wait(16);
        assert_near(
            drawn_top(h, "a.rs"),
            row_count * (1.0 - remaining_share(16.0)),
        );
        // Вторая страница начинается с того, что нарисовано сейчас.
        let second_start = drawn_top(h, "a.rs");
        h.key("PageDown");
        assert_near(drawn_top(h, "a.rs"), second_start);
        h.wait(1000);
        let caret_line = h.see::<Caret>(&h.path("a.rs")).unwrap().position.line as f64;
        assert_near(caret_line, 2.0 * row_count);
        assert_near(
            drawn_top(h, "a.rs"),
            (second_start + row_count).max(caret_line + 1.0 - row_count),
        );
    });
}

/// Текст, перечитанный с диска, продолжает плавную прокрутку с того же места.
#[test]
fn reload_does_not_stop_the_animation() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        h.wheel(pointer_over(h, "a.rs"), 10.0);
        h.wait(16);
        let top_before_reload = drawn_top(h, "a.rs");
        h.change_on_disk("a.rs", &format!("{}\nконец", numbered_lines()));
        assert_near(drawn_top(h, "a.rs"), top_before_reload);
        h.wait(1000);
        assert_near(drawn_top(h, "a.rs"), 30.0);
    });
}

/// Повтор известия о прежних промежутках между строками не начинает плавную прокрутку заново.
#[test]
fn repeated_gaps_do_not_touch_the_animation() {
    both_repo(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        h.settle();
        assert!(
            h.see::<LineGaps>(&(ComponentId::Changes, h.path("a.rs")))
                .is_some()
        );
        h.wheel(pointer_over(h, "a.rs"), 10.0);
        h.wait(16);
        let viewport = h.see::<Viewport>(&h.path("a.rs")).unwrap().clone();
        assert!(viewport.vertical_animation.is_some());
        h.check();
        assert_eq!(h.see::<Viewport>(&h.path("a.rs")), Some(&viewport));
    });
}

/// Пока полоса прокрутки видна целиком, кадры не нужны; пока гаснет - нужны, а после этого окно
/// ничего не ждёт.
#[test]
fn bar_goes_out_after_the_scroll() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        // Без фокуса курсор не мигает: все сроки и кадры - прокрутки и полосы.
        h.focus_window(false);
        h.open("a.rs", false);
        assert!(
            h.exec
                .sleep_until_except(Some(crate::exec::ComponentId::Session))
                .is_none()
        );
        h.touch(pointer_over(h, "a.rs"), Some((0.0, -40.0)));
        let initial_count = h.exec.frame_count();
        h.advance_and_wake(BAR_VISIBLE_TIME - BAR_FADE / 2);
        assert_eq!(
            h.exec.frame_count() - initial_count,
            0,
            "полоса ещё видна целиком"
        );
        h.advance_and_wake(BAR_FADE * 3 / 4);
        assert_eq!(h.exec.frame_count() - initial_count, 1, "гаснет");
        h.advance_and_wake(BAR_FADE);
        assert_eq!(h.exec.frame_count() - initial_count, 2, "погасла");
        assert!(
            h.exec
                .sleep_until_except(Some(crate::exec::ComponentId::Session))
                .is_none()
        );
    });
}

/// Сколько ячеек по ширине видно в области текста `name`.
fn visible_columns(h: &Harness, name: &str) -> f64 {
    let area_place = crate::exec::place_of(&h.exec, &h.text_area(name)).unwrap();
    let grid = h.see::<Viewport>(&h.path(name)).unwrap().grid;

    (area_place.width - f64::from(grid.gutter)) / f64::from(grid.cell)
}

#[test]
fn text_rolls_sideways_to_its_longest_line() {
    let long_text = format!("{}\n{}", "x".repeat(300), numbered_lines());
    in_both_orders(&[("a.rs", &long_text)], |h| {
        h.open("a.rs", false);
        let point = pointer_over(h, "a.rs");
        let max_left = 301.0 - visible_columns(h, "a.rs");
        h.wheel_sideways(point, 4.0);
        h.wait(1000);
        assert_near(scroll_position(h, "a.rs").1, 12.0);
        assert_near(scroll_position(h, "a.rs").0, 0.0);
        // Пальцы прокручивают только по той оси, по которой сдвинулись дальше.
        h.touch(point, Some((-60.0, -40.0)));
        let cell = f64::from(h.see::<Viewport>(&h.path("a.rs")).unwrap().grid.cell);
        assert_near(scroll_position(h, "a.rs").1, 12.0 + 90.0 / cell);
        assert_near(scroll_position(h, "a.rs").0, 0.0);
        h.touch(point, Some((-20.0, -40.0)));
        assert_near(scroll_position(h, "a.rs").1, 12.0 + 90.0 / cell);
        assert_near(scroll_position(h, "a.rs").0, 3.0);
        h.wheel_sideways(point, 500.0);
        h.wait(1000);
        assert_near(scroll_position(h, "a.rs").1, max_left);
        h.configure(|settings| settings.wrap = true);
        let wrapped_rows = h.rows(&h.text_area("a.rs"));
        h.wheel_sideways(point, 2.0);
        h.wait(16);
        assert_eq!(
            h.rows(&h.text_area("a.rs")),
            wrapped_rows,
            "переносимый вбок не едет"
        );
        assert_eq!(scroll_position(h, "a.rs").1, 0.0);
    });
}

#[test]
fn caret_beyond_the_right_edge_is_shown() {
    let long_line = "слово ".repeat(60);
    in_both_orders(&[("a.rs", &format!("{long_line}\nx"))], |h| {
        h.open("a.rs", false);
        for _ in 0..150 {
            h.key("Right");
        }
        assert_near(
            scroll_position(h, "a.rs").1,
            151.0 - visible_columns(h, "a.rs"),
        );
    });
}

/// Меню, открытое у курсора, движется вместе с текстом и вбок.
#[test]
fn menu_at_the_text_rides_sideways() {
    let long_line = "x".repeat(300);
    in_both_orders(&[("a.rs", &long_line)], |h| {
        h.open("a.rs", false);
        for _ in 0..20 {
            h.key("Right");
        }
        h.menu_at_caret("a.rs");
        let menu_area = crate::exec::view::AreaKey::new(
            crate::exec::ComponentId::Popup,
            crate::exec::view::AreaId::Menu,
        );
        let menu_left = |h: &Harness| crate::exec::place_of(&h.exec, &menu_area).unwrap().x;
        let initial_left = menu_left(h);
        h.wheel_sideways(pointer_over(h, "a.rs"), 2.0);
        assert!((initial_left - menu_left(h)).abs() <= 1.0);
        h.wait(1000);
        let cell_width = f64::from(h.see::<Viewport>(&h.path("a.rs")).unwrap().grid.cell);
        assert!(
            (initial_left - 6.0 * cell_width - menu_left(h)).abs() <= 1.0,
            "{initial_left} {} {cell_width}",
            menu_left(h)
        );
    });
}

/// Меню, прижатое к правому краю, стоит на месте, пока до края не дойдёт курсор, у которого оно
/// открыто.
#[test]
fn menu_at_the_edge_waits_for_its_place_of_the_text() {
    let long_line = "x".repeat(300);
    in_both_orders(&[("a.rs", &long_line)], |h| {
        h.open("a.rs", false);
        for _ in 0..40 {
            h.key("Right");
        }
        h.menu_at_caret("a.rs");
        let menu_area = crate::exec::view::AreaKey::new(
            crate::exec::ComponentId::Popup,
            crate::exec::view::AreaId::Menu,
        );
        let menu_left = |h: &Harness| crate::exec::place_of(&h.exec, &menu_area).unwrap().x;
        let edge_left = menu_left(h);
        h.wheel_sideways(h.at(&h.text_area("a.rs"), 0, 2), 8.0);
        let mut menu_lefts = Vec::new();
        for _ in 0..40 {
            menu_lefts.push(menu_left(h));
            h.wait(8);
        }
        assert!(
            menu_lefts.iter().filter(|&&x| x == edge_left).count() > 1,
            "{menu_lefts:?}"
        );
        assert!(menu_lefts.is_sorted_by(|a, b| a >= b));
        assert!(
            menu_left(h) < edge_left - 1.0,
            "{:?} {:?} {:?}",
            scroll_position(h, "a.rs"),
            crate::exec::place_of(&h.exec, &h.text_area("a.rs")),
            h.exec.views().place(&menu_area)
        );
    });
}

/// При смене размера окна с переносом строк текст остаётся на месте и к курсору не прокручивается.
#[test]
fn resize_keeps_the_text_where_it_is() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.rs", false);
        h.wheel(pointer_over(h, "a.rs"), 10.0);
        h.wait(1000);
        h.resize(500.0, 300.0);
        assert_near(drawn_top(h, "a.rs"), 30.0);
        h.wait(1000);
        assert_near(drawn_top(h, "a.rs"), 30.0);
    });
}

/// Место, к которому попросили перейти до показа текста, видно сразу при показе.
#[test]
fn place_asked_before_the_text_is_shown_is_seen_with_it() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        let (path, position) = (h.path("a.rs"), Some((150, 0).into()));
        let params = crate::texts::msg::OpenParams {
            show: true,
            ..Default::default()
        };
        h.exec.send(crate::texts::msg::TextsMsg::Open {
            path,
            at: position,
            params,
        });
        h.settle();
        let viewport = h.see::<Viewport>(&h.path("a.rs")).unwrap();
        assert!(viewport.find((150, 0)).is_some(), "{}", viewport.top);
        assert!(viewport.top > 100.0);
    });
}

/// Скорость складывается из недавних движений, а второй отрыв пальцев инерции не добавляет.
#[test]
fn speed_is_the_recent_way_and_is_spent_once() {
    in_both_orders(&[("a.rs", &numbered_lines())], |h| {
        h.open("a.rs", false);
        let point = pointer_over(h, "a.rs");
        h.touch(point, Some((0.0, -40.0)));
        h.wait(20);
        h.touch(point, Some((0.0, -40.0)));
        h.touch(point, None);
        let inertia_distance =
            3.0 * (1.0 + decay_factor(20.0, VELOCITY_DECAY)) / VELOCITY_DECAY * INERTIA_DECAY;
        assert_near(scroll_position(h, "a.rs").0, 6.0 + inertia_distance);
        h.wait(10);
        h.touch(point, None);
        assert_near(scroll_position(h, "a.rs").0, 6.0 + inertia_distance);
    });
}

#[test]
fn page_of_a_wrapped_text_is_counted_in_rows() {
    let long_text = format!("{}\n{}", "слово ".repeat(2000), numbered_lines());
    in_both_orders(&[("a.rs", &long_text)], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.rs", false);
        let area_place = crate::exec::place_of(&h.exec, &h.text_area("a.rs")).unwrap();
        let row_count = (area_place.height / ROW_HEIGHT).floor();
        h.key("PageDown");
        h.key("PageDown");
        h.wait(1000);
        assert_near(scroll_position(h, "a.rs").0, row_count + 1.0);
        h.key("PageDown");
        h.wait(1000);
        assert_near(scroll_position(h, "a.rs").0, 2.0 * row_count + 1.0);
    });
}

/// Опубликованы все курсоры, главный среди них последний.
#[test]
fn every_caret_is_seen() {
    in_both_orders(&[("a.rs", "aa aa aa")], |h| {
        h.open("a.rs", false);
        for _ in 0..3 {
            h.key("Alt+J");
        }
        let caret = h.see::<Caret>(&h.path("a.rs")).unwrap();
        let visible_columns: Vec<_> = caret
            .carets
            .iter()
            .map(|range| range.position.column)
            .collect();
        assert_eq!(visible_columns, [2, 5, 8]);
        assert_eq!(caret.carets.last().unwrap().position, caret.position);
    });
}
