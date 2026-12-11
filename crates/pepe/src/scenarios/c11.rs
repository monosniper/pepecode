//! C11 "Подсказки": Ctrl+P - `HintsMsg::Signature` -> вопрос `Servers` по билету; указатель над
//! словом - `HintsMsg::Pointer` и `NavMsg::Pointer` от `Mouse`, срок "подсказка у слова" -
//! вопрос о слове; Ctrl над словом - вопрос `Nav` о ссылке; видимые строки - `Fact::Caret`.
//! Подложного сервера в обвязке нет до Т7а (`Scene::server`): `Servers` отказывает сразу, ответы
//! сервера (`reply(Servers, "Reply")`) не построить - трассы держит храповик К11. Указателя в
//! обвязке нет до Т21а: его заменяют сообщения от имени `Mouse`. Подсказки в коде: вопрос о них
//! задан при открытии и ждёт у `Servers`, пока сервер узнает текст, - на `Caret` после PageDown
//! нового вопроса нет (сервера нет до Т7а).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::texts::msg::TextsMsg;
    use crate::lang::hints::msg::{Call, HintsMsg};
    use crate::lang::nav::msg::NavMsg;

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    const TRACE_1: &str = r#"
- to(Keymap, Hints, "Signature")
  - to(Hints, Servers, "Ask")
    - to(Servers, Hints, "Answered")
"#;

    const TRACE_2: &str = r#"
- to(Mouse, Nav, "Pointer")
- to(Mouse, Hints, "Pointer")
- deadline(Hints, "подсказка у слова")
  - to(Hints, Servers, "Ask")
    - to(Servers, Hints, "Answered")
"#;

    const TRACE_3: &str = r#"
- to(Mouse, Nav, "Pointer")
  - to(Nav, Servers, "Ask")
    - to(Servers, Nav, "Answered")
"#;

    const TRACE_4: &str = r#"
- to(Keymap, Texts, "Apply")
  - to(Texts, Notice, "Clear")
  - fact(Texts, "Caret")
"#;

    /// Показан `.rs` с вызовом; без серверов, git, проверок; подсказок не видно.
    fn scene(s: Scene) -> Scene {
        let text = "fn a(x: u8) {}\nfn b() {\n    a(1);\n}\n".repeat(40);
        s.project(&[("a.rs", text.as_str())]).open("a.rs")
    }

    /// Слово `a` в начале строки 2.
    fn word() -> Option<pepe_core::Cursor> {
        Some(pepe_core::Cursor { line: 2, column: 4 })
    }

    fn signature(h: &mut Harness) {
        h.send(Part::Keymap, HintsMsg::Signature(Call::Invoked));
    }

    fn rest(h: &mut Harness) {
        let at = (200.0, 120.0);
        h.send(
            Part::Mouse,
            NavMsg::Pointer {
                at,
                pointed: word(),
                held: false,
            },
        );
        let (pointed, calm, over_card) = (word(), true, false);
        h.send(
            Part::Mouse,
            HintsMsg::Pointer {
                pointed,
                calm,
                over_card,
            },
        );
        h.advance(std::time::Duration::from_secs(1));
    }

    fn link(h: &mut Harness) {
        let at = (200.0, 120.0);
        h.send(
            Part::Mouse,
            NavMsg::Pointer {
                at,
                pointed: word(),
                held: true,
            },
        );
    }

    fn page(h: &mut Harness) {
        let command = pepe_core::Command::Move {
            motion: pepe_core::Motion::Lines(30),
            select: false,
        };
        h.send(
            Part::Keymap,
            TextsMsg::Apply {
                on: crate::editor::texts::msg::On::Shown,
                command,
                scroll: crate::editor::texts::msg::ScrollAfter::Glide(30.0),
            },
        );
    }

    #[test]
    fn trace_1() {
        scenario!(C11, scene: scene, steps: signature).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        scenario!(C11, scene: scene, steps: rest).expect_trace(TRACE_2);
    }

    #[test]
    fn trace_3() {
        scenario!(C11, scene: scene, steps: link).expect_trace(TRACE_3);
    }

    #[test]
    fn trace_4() {
        scenario!(C11, scene: scene, steps: page).expect_trace(TRACE_4);
    }

    /// Текст закрыт, пока поток разбирал набранное после Ctrl+P: цвета отброшены. Поток
    /// "подсказка" без ответа сервера не запустить (Т7а).
    #[test]
    fn colors_of_a_text_closed_after_a_signature_are_dropped() {
        let closed = |h: &mut Harness| {
            signature(h);
            h.key("B");
            let held = h.hold(Part::Parse, HIGHLIGHT);
            let path = h.path("a.rs");
            h.send(Part::Guard, TextsMsg::Drop(vec![path]));
            h.late_reply(held);
        };
        scenario!(C11, scene: scene, steps: closed);
    }

    /// `Hints` упал на Ctrl+P: вопрос не задан, следующий идёт как обычно; копии сходятся.
    #[test]
    fn panic_on_signature_resets_hints_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Hints, Step::Msg("Signature"));
            signature(h);
            signature(h);
        };
        scenario!(C11, scene: scene, steps: fall).copies_agree();
    }

    /// `Nav` упал на ответе о ссылке: билетов к `Servers` ни у кого нет, копии сходятся.
    #[test]
    fn panic_on_answered_resets_nav_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Nav, Step::Msg("Answered"));
            link(h);
        };
        scenario!(C11, scene: scene, steps: fall).copies_agree();
    }
}
