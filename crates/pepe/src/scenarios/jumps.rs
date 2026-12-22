//! Переходы и указатель в двух панелях: недочитанный переход, прыжок по изменениям в истории,
//! первое нажатие и колесо над панелью без фокуса.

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

fn at(line: usize, column: usize) -> TextPosition {
    TextPosition { line, column }
}

fn caret(h: &Harness, name: &str) -> TextPosition {
    h.see::<Caret>(&h.path(name)).unwrap().position
}

fn selected(h: &Harness, name: &str) -> Option<(TextPosition, TextPosition)> {
    h.see::<Caret>(&h.path(name)).unwrap().selection
}

fn top(h: &Harness, name: &str) -> f64 {
    h.see::<Viewport>(&h.path(name)).unwrap().top
}

fn cell(h: &Harness, name: &str, row: usize, cell: usize) -> Point {
    h.at(&h.text_area(name), row, cell)
}

fn long(word: &str, count: usize) -> String {
    (0..count).map(|line| format!("{word} {line}\n")).collect()
}

/// Переход к месту в соседней панели ещё читается, тот же файл открыт без места в своей: место и
/// соседняя панель забыты.
#[test]
fn any_opening_forgets_the_unfinished_jump() {
    in_both_orders(&[("here.txt", "x\n"), ("far.txt", "0\n1\n2\n3\n")], |h| {
        h.open("here.txt", false);
        let how = OpenParams {
            in_other_pane: true,
            show: true,
            cause: JumpCause::Jump,
            ..OpenParams::default()
        };
        let path = h.path("far.txt");
        let at = Some((2, 0).into());
        h.exec.send(TextsMsg::Open { path, at, how });
        let read = h.run_works();
        h.ask_open("far.txt", false);
        h.finish(read);
        h.settle();
        assert_eq!(h.tabs(), "!here.txt *far.txt|");
        assert_eq!(caret(h, "far.txt").line, 0);
        assert_eq!(h.focus(), h.text_area("far.txt"));
    });
}

/// Просмотр ветки, в которой `hop.txt` сменился в строках 1 и 3.
fn reviewing(reversed: bool) -> Harness {
    let mut h = Harness::not_started(&[("hop.txt", "a\nb\nc\nd\ne\n")], reversed);
    git(&h, &["init", "-q", "-b", "trunk"]);
    git(&h, &["add", "-A"]);
    git(&h, &["commit", "-q", "-m", "начало"]);
    let base = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(h.path(""))
        .output()
        .expect("git");
    let base = String::from_utf8_lossy(&base.stdout).trim().to_owned();
    std::fs::write(h.path("hop.txt"), "a\nB\nc\nD\ne\n").unwrap();
    git(&h, &["commit", "-q", "-am", "ветка"]);
    h.begin();
    let label = Some("ветка".into());
    h.exec.send(VcsMsg::ReviewWindow { base, label });
    h.settle();

    h
}

/// F7 к изменённой строке пишется в историю: Alt+Left - назад, Alt+Right - снова к ней.
#[test]
fn changed_line_hop_is_a_jump_back_and_forth() {
    for reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = reviewing(reversed);
        h.open("hop.txt", false);
        h.work();
        assert_eq!(caret(&h, "hop.txt").line, 1, "первое изменённое место");
        h.key("F7");
        assert_eq!(caret(&h, "hop.txt").line, 3);
        h.key("Alt+Left");
        assert_eq!(caret(&h, "hop.txt").line, 1);
        h.key("Alt+Right");
        assert_eq!(caret(&h, "hop.txt").line, 3);
        h.check();
    }
}

/// Первое нажатие левой кнопкой в текст панели без фокуса сразу ставит курсор в место нажатия,
/// выделение мышью от него начинается сразу.
#[test]
fn press_in_the_text_of_the_other_pane_places_the_caret_at_once() {
    let text = long("одно", 100);
    in_both_orders(&[("a.txt", &text), ("b.txt", &text)], |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        h.key("Ctrl+1");
        assert_eq!(h.focus(), h.text_area("a.txt"));
        let (from, to) = (cell(h, "b.txt", 2, 3), cell(h, "b.txt", 4, 3));
        h.exec.move_pointer(from);
        h.exec.press(from, Button::Left);
        assert_eq!(h.focus(), h.text_area("b.txt"));
        assert_eq!(caret(h, "b.txt"), at(2, 3));
        h.exec.move_pointer(to);
        h.exec.release(to, Button::Left);
        assert_eq!(selected(h, "b.txt"), Some((at(2, 3), at(4, 3))));
        assert_eq!(caret(h, "b.txt"), at(4, 3));
        assert_eq!(selected(h, "a.txt"), None);
    });
}

/// Нарисованный верх текста `name` в рядах: строки текста - их номера.
fn drawn(h: &Harness, name: &str) -> f64 {
    let rows = h.rows(&h.text_area(name));
    let (place, text) = rows.first().expect("область не нарисована");

    text.parse::<f64>().expect("номер ряда") + (h.top(name) - place.y) / ROW_HEIGHT
}

/// Колесо над панелью без фокуса, сразу - над своей: плавная прокрутка другой стоит, где была,
/// своя листается, фокус на месте.
#[test]
fn wheel_over_the_other_pane_then_over_its_own_stops_the_other() {
    let text: String = (0..200).map(|line| format!("{line}\n")).collect();
    in_both_orders(&[("a.txt", &text), ("b.txt", &text)], |h| {
        h.open("a.txt", false);
        h.open("b.txt", true);
        let focus = h.focus();
        assert_eq!(focus, h.text_area("b.txt"));
        h.wheel(cell(h, "a.txt", 1, 1), 3.0);
        h.wait(16);
        let rolled = drawn(h, "a.txt");
        assert!(0.0 < rolled && rolled < 9.0, "доезд идёт: {rolled}");
        h.wheel(cell(h, "b.txt", 1, 1), 3.0);
        h.wait(1000);
        let stopped = drawn(h, "a.txt");
        assert!(
            (stopped - rolled).abs() < 1.0 / ROW_HEIGHT,
            "{stopped} {rolled}"
        );
        assert!(
            (top(h, "a.txt") - rolled).abs() < 1.0 / ROW_HEIGHT,
            "{rolled}"
        );
        assert!(drawn(h, "b.txt") > 8.0, "своя листается");
        assert_eq!(h.focus(), focus);
    });
}
