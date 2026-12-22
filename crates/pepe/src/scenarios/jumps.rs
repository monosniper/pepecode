//! Переходы и указатель в двух панелях: переход, который ещё читает файл, переход по изменённым
//! строкам в истории, первое нажатие и колесо над панелью без фокуса.

use std::process::Command;

use pepe_core::TextPosition;

use super::{
    harness::{Harness, ROW_HEIGHT, in_both_orders},
    vcs::git,
};
use crate::{
    exec::{input::Button, view::Point},
    texts::{
        msg::{JumpCause, OpenParams, TextsMsg},
        view::{Caret, Viewport},
    },
    vcs::msg::VcsMsg,
};

fn position(line: usize, column: usize) -> TextPosition {
    TextPosition { line, column }
}

fn caret_position(h: &Harness, name: &str) -> TextPosition {
    h.see::<Caret>(&h.path(name)).unwrap().position
}

fn selection(h: &Harness, name: &str) -> Option<(TextPosition, TextPosition)> {
    h.see::<Caret>(&h.path(name)).unwrap().selection
}

fn target_top(h: &Harness, name: &str) -> f64 {
    h.see::<Viewport>(&h.path(name)).unwrap().top
}

fn cell_point(h: &Harness, name: &str, row: usize, column: usize) -> Point {
    h.at(&h.text_area(name), row, column)
}

fn numbered_lines(word: &str, count: usize) -> String {
    (0..count).map(|line| format!("{word} {line}\n")).collect()
}

/// Файл для перехода в соседнюю панель ещё читается, и его же открывают в своей панели без места:
/// прежние место и панель забываются.
#[test]
fn any_opening_forgets_the_unfinished_jump() {
    in_both_orders(&[("here.txt", "x\n"), ("far.txt", "0\n1\n2\n3\n")], |h| {
        h.open("here.txt", false);
        let params = OpenParams {
            in_other_pane: true,
            show: true,
            cause: JumpCause::Jump,
            ..OpenParams::default()
        };
        let path = h.path("far.txt");
        h.exec.send(TextsMsg::Open {
            path,
            at: Some((2, 0).into()),
            how: params,
        });
        let finished = h.run_works();
        h.ask_open("far.txt", false);
        h.finish(finished);
        h.settle();
        assert_eq!(h.tabs(), "!here.txt *far.txt|");
        assert_eq!(caret_position(h, "far.txt").line, 0);
        assert_eq!(h.focus(), h.text_area("far.txt"));
    });
}

/// Открывает просмотр ветки, в которой в `hop.txt` изменены строки 1 и 3.
fn review_window(reversed: bool) -> Harness {
    let mut h = Harness::not_started(&[("hop.txt", "a\nb\nc\nd\ne\n")], reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "начало"]);
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(h.path(""))
        .output()
        .expect("git");
    let base = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    std::fs::write(h.path("hop.txt"), "a\nB\nc\nD\ne\n").unwrap();
    git(&h, &["commit", "-q", "-am", "ветка"]);
    h.begin();
    let label = Some("ветка".into());
    h.exec.send(VcsMsg::ReviewWindow { base, label });
    h.settle();

    h
}

/// Переход F7 к изменённой строке пишется в историю: Alt+Left возвращает назад, Alt+Right - снова к
/// ней.
#[test]
fn changed_line_hop_is_a_jump_back_and_forth() {
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = review_window(reversed);
        h.open("hop.txt", false);
        h.work();
        assert_eq!(
            caret_position(&h, "hop.txt").line,
            1,
            "первое изменённое место"
        );
        h.key("F7");
        assert_eq!(caret_position(&h, "hop.txt").line, 3);
        h.key("Alt+Left");
        assert_eq!(caret_position(&h, "hop.txt").line, 1);
        h.key("Alt+Right");
        assert_eq!(caret_position(&h, "hop.txt").line, 3);
        h.check();
    }
}

/// Первое же левое нажатие в тексте панели без фокуса ставит курсор, и от него сразу начинается
/// выделение.
#[test]
fn press_in_the_text_of_the_other_pane_places_the_caret_at_once() {
    let text = numbered_lines("одно", 100);
    in_both_orders(&[("a.txt", &text), ("b.txt", &text)], |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        h.key("Ctrl+1");
        assert_eq!(h.focus(), h.text_area("a.txt"));
        let (from, to) = (cell_point(h, "b.txt", 2, 3), cell_point(h, "b.txt", 4, 3));
        h.exec.move_pointer(from);
        h.exec.press(from, Button::Left);
        assert_eq!(h.focus(), h.text_area("b.txt"));
        assert_eq!(caret_position(h, "b.txt"), position(2, 3));
        h.exec.move_pointer(to);
        h.exec.release(to, Button::Left);
        assert_eq!(
            selection(h, "b.txt"),
            Some((position(2, 3), position(4, 3)))
        );
        assert_eq!(caret_position(h, "b.txt"), position(4, 3));
        assert_eq!(selection(h, "a.txt"), None);
    });
}

/// Верх нарисованного текста `name` в рядах. Строки текста содержат свои номера.
fn drawn_top(h: &Harness, name: &str) -> f64 {
    let rows = h.rows(&h.text_area(name));
    let (rect, number) = rows.first().expect("область не нарисована");

    number.parse::<f64>().expect("номер ряда") + (h.top(name) - rect.y) / ROW_HEIGHT
}

/// Колесо крутят над панелью без фокуса и сразу же над панелью с фокусом: первая останавливается,
/// где была, вторая листается, фокус остаётся на месте.
#[test]
fn wheel_over_the_other_pane_then_over_its_own_stops_the_other() {
    let text: String = (0..200).map(|line| format!("{line}\n")).collect();
    in_both_orders(&[("a.txt", &text), ("b.txt", &text)], |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        let focus = h.focus();
        assert_eq!(focus, h.text_area("b.txt"));
        h.wheel(cell_point(h, "a.txt", 1, 1), 3.0);
        h.wait(16);
        let rolling_top = drawn_top(h, "a.txt");
        assert!(
            0.0 < rolling_top && rolling_top < 9.0,
            "доезд идёт: {rolling_top}"
        );
        h.wheel(cell_point(h, "b.txt", 1, 1), 3.0);
        h.wait(1000);
        let stopped_top = drawn_top(h, "a.txt");
        assert!(
            (stopped_top - rolling_top).abs() < 1.0 / ROW_HEIGHT,
            "{stopped_top} {rolling_top}"
        );
        assert!(
            (target_top(h, "a.txt") - rolling_top).abs() < 1.0 / ROW_HEIGHT,
            "{rolling_top}"
        );
        assert!(drawn_top(h, "b.txt") > 8.0, "своя листается");
        assert_eq!(h.focus(), focus);
    });
}
