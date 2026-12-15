//! Прокрутка текста: колесо, пальцы, предел, показ курсора, полоса.

use super::harness::{Harness, LINE, both};
use crate::{
    exec::view::Point,
    texts::view::{Caret, Viewport},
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

    text.parse::<f64>().expect("номер ряда") + (h.top(name) - place.y) / LINE
}

/// С точностью до точки экрана.
fn near(one: f64, other: f64) {
    assert!((one - other).abs() < 1.0 / LINE, "{one} {other}");
}

fn over(h: &Harness, name: &str) -> Point {
    h.at(&h.text_area(name), 3, 3)
}

fn view(h: &Harness, name: &str) -> (f64, f64) {
    let view = h.see::<Viewport>(&h.path(name)).unwrap();

    (view.top, view.left)
}

/// Остаток пути щелчков через `ms` миллисекунд.
fn left(ms: f64) -> f64 {
    (-ms / 50.0).exp()
}

#[test]
fn clicks_add_up_and_the_way_fades() {
    both(&[("a.rs", &lines())], |h| {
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
        assert_eq!(h.see::<Caret>(&h.path("a.rs")).unwrap().cursor.line, 0);
    });
}

#[test]
fn fingers_move_at_once_and_their_speed_fades() {
    both(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        let at = over(h, "a.rs");
        h.touch(at, Some((0.0, -40.0)));
        near(drawn(h, "a.rs"), 3.0);
        h.wait(8);
        h.touch(at, None);
        // Скорость - недавний путь, гаснущий за 40 мс; инерция гаснет за 325 мс.
        let path = 3.0 * (-8.0f64 / 40.0).exp() / 0.04 * 0.325;
        near(view(h, "a.rs").0, 3.0 + path);
        h.wait(100);
        near(
            drawn(h, "a.rs"),
            3.0 + path * (1.0 - (-100.0f64 / 325.0).exp()),
        );
        h.wheel(at, -1.0);
        h.wait(3000);
        let inertia_taken_off = 3.0 + path * (1.0 - (-100.0f64 / 325.0).exp()) - 3.0;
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
    both(&[("a.rs", &lines())], |h| {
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

/// До предела текст доезжает с той же скоростью, что без него, и стоит.
#[test]
fn glide_hits_the_end_of_the_file() {
    both(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        let at = over(h, "a.rs");
        let last = COUNT as f64 - 1.0;
        h.wheel(at, 100.0);
        near(view(h, "a.rs").0, last);
        h.wait(20);
        near(drawn(h, "a.rs"), 300.0 * (1.0 - left(20.0)));
        h.wait(60);
        near(drawn(h, "a.rs"), last);
        // Упёрлось - остатка нет: назад едет сразу.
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
    both(&[("a.rs", &lines()), ("b.rs", &lines())], |h| {
        h.open("a.rs", false);
        h.wheel(over(h, "a.rs"), 3.0);
        h.wait(16);
        let stopped = drawn(h, "a.rs");
        h.open("b.rs", false);
        assert!(
            h.exec.sleep_until().is_none(),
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
fn typing_stops_the_glide_and_shows_the_caret_at_once() {
    both(&[("a.rs", &lines())], |h| {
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

/// Рядов на экране `page`, курсор - в последнем ряду перенесённой строки.
#[test]
fn caret_in_a_wrapped_line_is_shown_by_its_row() {
    let long = format!("{}\n{}", "слово ".repeat(2000), lines());
    both(&[("a.rs", &long)], |h| {
        h.configure(|settings| settings.wrap = true);
        h.open("a.rs", false);
        let path = h.path("a.rs");
        let rows = h.see::<Viewport>(&path).unwrap().rows.clone();
        assert!(rows.iter().all(|row| row.line == 0), "одна строка на экран");
        for _ in 0..40 {
            h.key("Down");
        }
        let view = h.see::<Viewport>(&path).unwrap();
        let cursor = h.see::<Caret>(&path).unwrap().cursor;
        let place = crate::exec::place_of(&h.exec, &h.text_area("a.rs")).unwrap();
        let page = (place.height / LINE).floor();
        assert!(cursor.line == 0 && cursor.column > 0);
        near(view.top, 41.0 - page);
        let at = view.find((0, cursor.column)).expect("курсор виден");
        assert_eq!(at.y, (page - 1.0) * LINE);
    });
}

#[test]
fn page_glides_with_the_caret() {
    both(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        let place = crate::exec::place_of(&h.exec, &h.text_area("a.rs")).unwrap();
        let page = (place.height / LINE).floor();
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
        let line = h.see::<Caret>(&h.path("a.rs")).unwrap().cursor.line as f64;
        near(line, 2.0 * page);
        near(drawn(h, "a.rs"), (from + page).max(line + 1.0 - page));
    });
}

/// Перечитанный с диска текст едет дальше со своего места.
#[test]
fn reload_does_not_stop_the_glide() {
    both(&[("a.rs", &lines())], |h| {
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
    both(&[("a.rs", &lines())], |h| {
        h.open("a.rs", false);
        assert!(h.exec.sleep_until().is_none());
        h.touch(over(h, "a.rs"), Some((0.0, -40.0)));
        let before = h.exec.frames();
        h.wait(900);
        assert_eq!(h.exec.frames() - before, 0, "полоса ещё видна целиком");
        h.wait(150);
        assert_eq!(h.exec.frames() - before, 1, "гаснет");
        h.wait(200);
        assert_eq!(h.exec.frames() - before, 2, "погасла");
        assert!(h.exec.sleep_until().is_none());
    });
}
