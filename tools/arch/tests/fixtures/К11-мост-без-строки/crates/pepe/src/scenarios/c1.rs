//! C1 в мире образцов.

use crate::app::harness::{Order, Part, Scene, Step};

const TRACE: &str = "
- to(Files, Texts, \"Open\")
  - fact(Texts, \"OpenFailed\")
  - legacy(\"вкладка\")";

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
