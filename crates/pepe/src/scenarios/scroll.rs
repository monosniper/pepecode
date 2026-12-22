//! Прокрутка текста: колесо, пальцы, предел, показ курсора, полоса.

use super::harness::{Harness, ROW_HEIGHT, in_both_orders};
use crate::{
    exec::view::Point,
    texts::view::{Caret, Viewport},
};
use pepe_lib::editor::scroll::{
    BAR_FADE, BAR_VISIBLE_TIME, INERTIA_DECAY, NOTCH_DECAY, VELOCITY_DECAY,
};

const COUNT: usize = 200;

fn lines() -> String {
    let lines: Vec<String> = (0..COUNT).map(|at| at.to_string()).collect();

    lines.join("\n")
}

/// Нарисованный верх текста `name`, в рядах.
fn drawn(h: &Harness, name: &str) -> f64 {
    let rows = h.rows(&h.text_area(name));
    let (place, text) = rows.first().expect("область не нарисована");

    text.parse::<f64>().expect("номер ряда") + (h.top(name) - place.y) / ROW_HEIGHT
}

/// С точностью до точки экрана.
fn near(one: f64, other: f64) {
    assert!((one - other).abs() < 1.0 / ROW_HEIGHT, "{one} {other}");
}

fn over(h: &Harness, name: &str) -> Point {
    h.at(&h.text_area(name), 3, 3)
}

fn view(h: &Harness, name: &str) -> (f64, f64) {
    let view = h.see::<Viewport>(&h.path(name)).unwrap();

    (view.top, view.left)
}

fn fading(ms: f64, decay: f64) -> f64 {
    (-ms / 1000.0 / decay).exp()
}

/// Остаток пути щелчков через `ms` миллисекунд.
fn left(ms: f64) -> f64 {
    fading(ms, NOTCH_DECAY)
}

#[test]
fn clicks_add_up_and_the_way_fades() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        let at = over(h, "a.rs");
        h.wheel(at, 3.0);
        near(drawn(h, "a.rs"), 0.0);
        h.wait(16);
        let first = 9.0 * left(16.0);
        near(drawn(h, "a.rs"), 9.0 - first);
        h.wheel(at, 2.0);
        near(drawn(h, "a.rs"), 9.0 - first);
        h.wait(20);
        near(drawn(h, "a.rs"), 15.0 - (first + 6.0) * left(20.0));
        h.wait(1000);
        near(drawn(h, "a.rs"), 15.0);
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().position.line, 0);
    });
}

#[test]
fn fingers_move_at_once_and_their_speed_fades() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        let at = over(h, "a.rs");
        h.touch(at, Some((0.0, -40.0)));
        near(drawn(h, "a.rs"), 3.0);
        h.wait(8);
        h.touch(at, None);
        // Скорость - недавний путь, гаснущий за `VELOCITY_DECAY`; инерция гаснет за `INERTIA_DECAY`.
        let path = 3.0 * fading(8.0, VELOCITY_DECAY) / VELOCITY_DECAY * INERTIA_DECAY;
        near(view(h, "a.rs").0, 3.0 + path);
        h.wait(100);
        near(
            drawn(h, "a.rs"),
            3.0 + path * (1.0 - fading(100.0, INERTIA_DECAY)),
        );
        h.wheel(at, -1.0);
        h.wait(3000);
        let inertia_taken_off = 3.0 + path * (1.0 - fading(100.0, INERTIA_DECAY)) - 3.0;
        near(drawn(h, "a.rs"), inertia_taken_off);

        // Постояли - скорости нет.
        h.touch(at, Some((0.0, -40.0)));
        h.wait(400);
        h.touch(at, None);
        h.wait(1000);
        near(drawn(h, "a.rs"), inertia_taken_off + 3.0);
    });
}

#[test]
fn fingers_stop_the_wheel_where_it_is_drawn() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        let at = over(h, "a.rs");
        h.wheel(at, 3.0);
        h.wait(16);
        let before = drawn(h, "a.rs");
        h.touch(at, Some((0.0, -40.0)));
        near(drawn(h, "a.rs"), before + 3.0);
        h.wait(500);
        near(drawn(h, "a.rs"), before + 3.0);
    });
}

/// При плавной прокрутке текст доходит до предела с той же скоростью, что без него, и стоит.
#[test]
fn animation_hits_the_end_of_the_file() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        let at = over(h, "a.rs");
        let last = COUNT as f64 - 1.0;
        h.wheel(at, 100.0);
        near(view(h, "a.rs").0, last);
        h.wait(20);
        near(drawn(h, "a.rs"), 300.0 * (1.0 - left(20.0)));
        h.wait(60);
        near(drawn(h, "a.rs"), last);
        // Упёрлось - остатка нет: назад прокручивается сразу.
        h.wheel(at, -1.0);
        h.wait(16);
        near(drawn(h, "a.rs"), last - 3.0 * (1.0 - left(16.0)));
        h.wheel(at, -100.0);
        h.wait(1000);
        near(drawn(h, "a.rs"), 0.0);
        h.wheel(at, -1.0);
        h.wait(16);
        near(drawn(h, "a.rs"), 0.0);
    });
}

#[test]
fn wheel_rolls_the_shown_text_only() {
    in_both_orders(&[("a.rs", &lines()), ("b.rs", &lines())], |h| {
        h.open("a.rs", false);
        h.wheel(over(h, "a.rs"), 3.0);
        h.wait(16);
        let stopped = drawn(h, "a.rs");
        h.open("b.rs", false);
        assert!(
            h.exec
                .sleep_until_except(Some(crate::exec::ComponentId::Session))
                .is_none(),
            "скрытый текст не едет и полосы у него нет"
        );
        h.wheel(over(h, "b.rs"), 4.0);
        h.wait(1000);
        near(view(h, "a.rs").0, stopped);
        near(view(h, "b.rs").0, 12.0);
        h.open("a.rs", false);
        near(drawn(h, "a.rs"), stopped);
    });
}

#[test]
fn typing_stops_the_animation_and_shows_the_caret_at_once() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        h.wheel(over(h, "a.rs"), 10.0);
        h.wait(1000);
        h.wheel(over(h, "a.rs"), 10.0);
        h.wait(16);
        h.key("x");
        let place = h.rows(&h.text_area("a.rs"))[0].clone();
        assert_eq!((place.0.y, place.1.as_str()), (h.top("a.rs"), "x0"));
        h.wait(1000);
        near(view(h, "a.rs").0, 0.0);
    });
}

/// Набор и любая команда тексту останавливают плавную прокрутку там, где он нарисован,
/// и когда курсор виден.
#[test]
fn typing_stops_the_animation_where_it_is_drawn() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        h.click(&h.text_area("a.rs"), 5, 0);
        h.wheel(over(h, "a.rs"), 1.0);
        h.wait(16);
        let at = drawn(h, "a.rs");
        assert!(at > 0.0 && at < 3.0, "{at}");
        h.key("x");
        h.wait(1000);
        near(drawn(h, "a.rs"), at);
        // Команда, которая курсора не показывает, плавную прокрутку тоже прерывает.
        h.wheel(over(h, "a.rs"), 1.0);
        h.wait(16);
        let at = drawn(h, "a.rs");
        h.key("Ctrl+A");
        h.wait(1000);
        near(drawn(h, "a.rs"), at);
    });
}

/// Рядов на экране `page`, курсор - в последнем ряду перенесённой строки.
#[test]
fn caret_in_a_wrapped_line_is_shown_by_its_row() {
    let long = format!("{}\n{}", "слово ".repeat(2000), lines());
    in_both_orders(&[("a.rs", &long)], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.rs", false);
        let path = h.path("a.rs");
        let rows = h.see::<Viewport>(&path).unwrap().rows.clone();
        assert!(rows.iter().all(|row| row.line == 0), "одна строка на экран");
        for _ in 0..40 {
            h.key("Down");
        }
        let view = h.see::<Viewport>(&path).unwrap();
        let position = h.see::<Caret>(&path).unwrap().position;
        let place = crate::exec::place_of(&h.exec, &h.text_area("a.rs")).unwrap();
        let page = (place.height / ROW_HEIGHT).floor();
        assert!(position.line == 0 && position.column > 0);
        near(view.top, 41.0 - page);
        let at = view.find((0, position.column)).expect("курсор виден");
        assert_eq!(at.y, (page - 1.0) * ROW_HEIGHT);
    });
}

#[test]
fn page_scrolls_with_the_caret() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        let place = crate::exec::place_of(&h.exec, &h.text_area("a.rs")).unwrap();
        let page = (place.height / ROW_HEIGHT).floor();
        h.key("PageDown");
        near(view(h, "a.rs").0, page);
        near(drawn(h, "a.rs"), 0.0);
        h.wait(16);
        near(drawn(h, "a.rs"), page * (1.0 - left(16.0)));
        // Вторая страница - от нарисованного.
        let from = drawn(h, "a.rs");
        h.key("PageDown");
        near(drawn(h, "a.rs"), from);
        h.wait(1000);
        let line = h.see::<Caret>(&h.path("a.rs")).unwrap().position.line as f64;
        near(line, 2.0 * page);
        near(drawn(h, "a.rs"), (from + page).max(line + 1.0 - page));
    });
}

/// Перечитанный с диска текст продолжает плавную прокрутку со своего места.
#[test]
fn reload_does_not_stop_the_animation() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        h.wheel(over(h, "a.rs"), 10.0);
        h.wait(16);
        let before = drawn(h, "a.rs");
        h.change_on_disk("a.rs", &format!("{}\nконец", lines()));
        near(drawn(h, "a.rs"), before);
        h.wait(1000);
        near(drawn(h, "a.rs"), 30.0);
    });
}

/// Угасание полосы просит кадры, до него окно спит, после - ничего не ждёт.
#[test]
fn bar_goes_out_after_the_scroll() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        assert!(
            h.exec
                .sleep_until_except(Some(crate::exec::ComponentId::Session))
                .is_none()
        );
        h.touch(over(h, "a.rs"), Some((0.0, -40.0)));
        let before = h.exec.frame_count();
        h.advance_and_wake(BAR_VISIBLE_TIME - BAR_FADE / 2);
        assert_eq!(h.exec.frame_count() - before, 0, "полоса ещё видна целиком");
        h.advance_and_wake(BAR_FADE * 3 / 4);
        assert_eq!(h.exec.frame_count() - before, 1, "гаснет");
        h.advance_and_wake(BAR_FADE);
        assert_eq!(h.exec.frame_count() - before, 2, "погасла");
        assert!(
            h.exec
                .sleep_until_except(Some(crate::exec::ComponentId::Session))
                .is_none()
        );
    });
}

/// Ячеек видно в области текста `name`.
fn columns(h: &Harness, name: &str) -> f64 {
    let place = crate::exec::place_of(&h.exec, &h.text_area(name)).unwrap();
    let grid = h.see::<Viewport>(&h.path(name)).unwrap().grid;

    (place.width - f64::from(grid.gutter)) / f64::from(grid.cell)
}

#[test]
fn text_rolls_sideways_to_its_longest_line() {
    let long = format!("{}\n{}", "x".repeat(300), lines());
    in_both_orders(&[("a.rs", &long)], |h| {
        h.open("a.rs", false);
        let at = over(h, "a.rs");
        let last = 301.0 - columns(h, "a.rs");
        h.sideways(at, 4.0);
        h.wait(1000);
        near(view(h, "a.rs").1, 12.0);
        near(view(h, "a.rs").0, 0.0);
        // Пальцы прокручивают по одной оси - той, по которой сдвинулись дальше.
        h.touch(at, Some((-60.0, -40.0)));
        let cell = f64::from(h.see::<Viewport>(&h.path("a.rs")).unwrap().grid.cell);
        near(view(h, "a.rs").1, 12.0 + 90.0 / cell);
        near(view(h, "a.rs").0, 0.0);
        h.touch(at, Some((-20.0, -40.0)));
        near(view(h, "a.rs").1, 12.0 + 90.0 / cell);
        near(view(h, "a.rs").0, 3.0);
        h.sideways(at, 500.0);
        h.wait(1000);
        near(view(h, "a.rs").1, last);
        h.configure(|settings| settings.wrap = true);
        let rows = h.rows(&h.text_area("a.rs"));
        h.sideways(at, 2.0);
        h.wait(16);
        assert_eq!(
            h.rows(&h.text_area("a.rs")),
            rows,
            "переносимый вбок не едет"
        );
        assert_eq!(view(h, "a.rs").1, 0.0);
    });
}

#[test]
fn caret_beyond_the_right_edge_is_shown() {
    let long = "слово ".repeat(60);
    in_both_orders(&[("a.rs", &format!("{long}\nx"))], |h| {
        h.open("a.rs", false);
        for _ in 0..150 {
            h.key("Right");
        }
        near(view(h, "a.rs").1, 151.0 - columns(h, "a.rs"));
    });
}

/// Меню у места текста движется и вбок вместе с ним.
#[test]
fn menu_at_the_text_rides_sideways() {
    let long = "x".repeat(300);
    in_both_orders(&[("a.rs", &long)], |h| {
        h.open("a.rs", false);
        for _ in 0..20 {
            h.key("Right");
        }
        h.menu_at_caret("a.rs");
        let menu = crate::exec::view::AreaKey::new(
            crate::exec::ComponentId::Popup,
            crate::exec::view::AreaId::Menu,
        );
        let left = |h: &Harness| crate::exec::place_of(&h.exec, &menu).unwrap().x;
        let before = left(h);
        h.sideways(over(h, "a.rs"), 2.0);
        assert!((before - left(h)).abs() <= 1.0);
        h.wait(1000);
        let cell = f64::from(h.see::<Viewport>(&h.path("a.rs")).unwrap().grid.cell);
        assert!(
            (before - 6.0 * cell - left(h)).abs() <= 1.0,
            "{before} {} {cell}",
            left(h)
        );
    });
}

/// У правого края меню стоит, пока его место текста не дойдёт до него.
#[test]
fn menu_at_the_edge_waits_for_its_place_of_the_text() {
    let long = "x".repeat(300);
    in_both_orders(&[("a.rs", &long)], |h| {
        h.open("a.rs", false);
        for _ in 0..40 {
            h.key("Right");
        }
        h.menu_at_caret("a.rs");
        let menu = crate::exec::view::AreaKey::new(
            crate::exec::ComponentId::Popup,
            crate::exec::view::AreaId::Menu,
        );
        let left = |h: &Harness| crate::exec::place_of(&h.exec, &menu).unwrap().x;
        let edge = left(h);
        h.sideways(h.at(&h.text_area("a.rs"), 0, 2), 8.0);
        let mut places = Vec::new();
        for _ in 0..40 {
            places.push(left(h));
            h.wait(8);
        }
        assert!(
            places.iter().filter(|&&x| x == edge).count() > 1,
            "{places:?}"
        );
        assert!(places.is_sorted_by(|a, b| a >= b));
        assert!(
            left(h) < edge - 1.0,
            "{:?} {:?} {:?}",
            view(h, "a.rs"),
            crate::exec::place_of(&h.exec, &h.text_area("a.rs")),
            h.exec.views().place(&menu)
        );
    });
}

/// Окно другого размера и перенос к курсору не прыгают.
#[test]
fn resize_keeps_the_text_where_it_is() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.rs", false);
        h.wheel(over(h, "a.rs"), 10.0);
        h.wait(1000);
        h.resize(500.0, 300.0);
        near(drawn(h, "a.rs"), 30.0);
    });
}

/// Место, названное до того, как текст показан, видно вместе с ним; полосы от этого нет.
#[test]
fn place_asked_before_the_text_is_shown_is_seen_with_it() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        let (path, at) = (h.path("a.rs"), Some((150, 0).into()));
        let how = crate::texts::msg::OpenParams {
            show: true,
            ..Default::default()
        };
        h.exec
            .send(crate::texts::msg::TextsMsg::Open { path, at, how });
        h.settle();
        let view = h.see::<Viewport>(&h.path("a.rs")).unwrap();
        assert!(view.find((150, 0)).is_some(), "{}", view.top);
        assert!(view.top > 100.0);
    });
}

/// Скорость - сумма недавних движений; второй отрыв её не повторяет.
#[test]
fn speed_is_the_recent_way_and_is_spent_once() {
    in_both_orders(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        let at = over(h, "a.rs");
        h.touch(at, Some((0.0, -40.0)));
        h.wait(20);
        h.touch(at, Some((0.0, -40.0)));
        h.touch(at, None);
        let path = 3.0 * (1.0 + fading(20.0, VELOCITY_DECAY)) / VELOCITY_DECAY * INERTIA_DECAY;
        near(view(h, "a.rs").0, 6.0 + path);
        h.wait(10);
        h.touch(at, None);
        near(view(h, "a.rs").0, 6.0 + path);
    });
}

#[test]
fn page_of_a_wrapped_text_is_counted_in_rows() {
    let long = format!("{}\n{}", "слово ".repeat(2000), lines());
    in_both_orders(&[("a.rs", &long)], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.rs", false);
        let place = crate::exec::place_of(&h.exec, &h.text_area("a.rs")).unwrap();
        let page = (place.height / ROW_HEIGHT).floor();
        h.key("PageDown");
        h.key("PageDown");
        h.wait(1000);
        near(view(h, "a.rs").0, page + 1.0);
        h.key("PageDown");
        h.wait(1000);
        near(view(h, "a.rs").0, 2.0 * page + 1.0);
    });
}

/// Опубликованы все курсоры, главный - последним.
#[test]
fn every_caret_is_seen() {
    in_both_orders(&[("a.rs", "aa aa aa")], |h| {
        h.open("a.rs", false);
        for _ in 0..3 {
            h.key("Alt+J");
        }
        let caret = h.see::<Caret>(&h.path("a.rs")).unwrap();
        let columns: Vec<_> = caret
            .carets
            .iter()
            .map(|range| range.position.column)
            .collect();
        assert_eq!(columns, [2, 5, 8]);
        assert_eq!(caret.carets.last().unwrap().position, caret.position);
    });
}
