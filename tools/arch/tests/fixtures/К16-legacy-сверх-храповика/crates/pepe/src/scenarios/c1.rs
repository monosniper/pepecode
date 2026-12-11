//! C1 в мире образцов.

use crate::app::harness::{Order, Part, Scene, Step};

/// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
/// - legacy("вкладка")
/// - legacy("строка статуса")
const TRACE: &str = "
- to(Files, Texts, \"Open\")
  - fact(Texts, \"OpenFailed\")
  - legacy(\"вкладка\")
  - legacy(\"строка статуса\")";

#[test]
fn trace() {
    let mut h = Scene::new().build(Order::Forward);
    h.expect_trace(TRACE);
}

#[test]
fn late() {
    let mut h = Scene::new().build(Order::Forward);
    h.late_reply(Part::Texts, "открытие файла");
}

#[test]
fn panic() {
    let mut h = Scene::new().build(Order::Forward);
    h.panic_in(Part::Texts, Step::Msg("Open"));
}
