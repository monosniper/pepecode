//! C11 "Подсказки": Ctrl+P - `HintsMsg::Signature` -> вопрос `Servers` по билету; указатель над
//! словом - `HintsMsg::Pointer` и `NavMsg::Pointer` от `Mouse`, срок "подсказка у слова" -
//! вопрос о слове; Ctrl над словом - вопрос `Nav` о ссылке; видимые строки - `Fact::Caret`.
//! Сервер - подложной обвязки (`Scene::server`). Указателя в обвязке нет до Т21а: его заменяют
//! сообщения от имени `Mouse`; корни `fact(Цикл, "Acted")` и `to(Цикл, Mouse, "Moved")` трассы 2
//! не построить - её держит храповик К11.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, fake::Replies, scenario};
    use crate::editor::texts::msg::TextsMsg;
    use crate::lang::hints::msg::HintsMsg;
    use crate::lang::nav::msg::NavMsg;
    use pepe_lib::lsp::Call;
    use pepe_lib::session::places::Placement;

    /// Потоки в трассе.
    const HIGHLIGHT: &str = "подсветка";
    const HOVER: &str = "подсказка";

    const TRACE_1: &str = r#"
- to(Keymap, Hints, "Signature")
  - to(Hints, Servers, "Ask")
- reply(Servers, "Reply")
  - to(Servers, Hints, "Answered")
"#;

    const TRACE_2: &str = r#"
- to(Mouse, Nav, "Pointer")
- to(Mouse, Hints, "Pointer")
- deadline(Hints, "подсказка у слова")
  - to(Hints, Servers, "Ask")
    - to(Servers, Hints, "Answered")
- reply(Servers, "Reply")
  - to(Servers, Hints, "Answered")
    - spawn(Hints, "подсказка")
- reply(Hints, "HoverReady")
"#;

    const TRACE_3: &str = r#"
- to(Mouse, Nav, "Pointer")
  - to(Nav, Servers, "Ask")
    - to(Servers, Nav, "Answered")
- reply(Servers, "Reply")
  - to(Servers, Nav, "Answered")
"#;

    const TRACE_4: &str = r#"
- to(Keymap, Texts, "Apply")
  - to(Texts, Notice, "Clear")
  - fact(Texts, "Caret")
    - to(Hints, Servers, "Ask")
- reply(Servers, "Reply")
  - to(Servers, Hints, "Answered")
    - to(Hints, Texts, "Inlays")
"#;

    /// Сервер Rust: параметры вызова, подсказка у слова, определение (вне проекта: ответу
    /// важно лишь, есть ли оно), подсказки в коде строк далеко ниже первого экрана.
    fn server() -> Replies {
        let capabilities = serde_json::json!({"capabilities": {
            "signatureHelpProvider": {"triggerCharacters": ["("]},
            "hoverProvider": true,
            "definitionProvider": true,
            "inlayHintProvider": true,
        }});
        let signature = serde_json::json!({"signatures": [{"label": "a(x: u8)",
            "parameters": [{"label": "x: u8"}]}], "activeSignature": 0, "activeParameter": 0});
        let hover = serde_json::json!({"contents": {"kind": "markdown", "value": "fn a(x: u8)"}});
        let at = |line, character| serde_json::json!({"line": line, "character": character});
        let range = serde_json::json!({"start": at(0, 3), "end": at(0, 4)});
        let definition = serde_json::json!([{"uri": "file:///a.rs", "range": range}]);
        let inlays = serde_json::json!([{"position": at(110, 6), "label": "x:", "kind": 2}]);

        (Replies::new().on("initialize", capabilities))
            .on("textDocument/signatureHelp", signature)
            .on("textDocument/hover", hover)
            .on("textDocument/definition", definition)
            .on("textDocument/inlayHint", inlays)
    }

    /// Показан `.rs` с вызовом, курсор - в вызове; сервер Rust готов и знает текст; без git,
    /// проверок; подсказки в коде включены.
    fn scene(s: Scene) -> Scene {
        let text = "fn a(x: u8) {}\nfn b() {\n    a(1);\n}\n".repeat(40);
        let call = pepe_core::Cursor { line: 2, column: 6 };
        let placement = Placement {
            carets: vec![(call, call)],
            top: (pepe_core::Cursor { line: 0, column: 0 }, 0.0),
            left: 0.0,
            folds: Vec::new(),
        };
        (s.settings("server.rust = rust-analyzer\n"))
            .project(&[("a.rs", text.as_str())])
            .server("rust", server())
            .placement("a.rs", placement)
            .open("a.rs")
    }

    /// Слово `a` в начале строки 2.
    fn word() -> Option<pepe_core::Cursor> {
        Some(pepe_core::Cursor { line: 2, column: 4 })
    }

    fn signature(h: &mut Harness) {
        h.send(Part::Keymap, HintsMsg::Signature(Call::Invoked));
        h.replies();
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
        h.replies();
        h.run(Part::Hints, HOVER);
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
        h.replies();
    }

    /// Сдвиг без доезда за строки, о которых спрошено при открытии (видимые и по экрану вокруг).
    fn page(h: &mut Harness) {
        let command = pepe_core::Command::Move {
            motion: pepe_core::Motion::Lines(100),
            select: false,
        };
        h.send(
            Part::Keymap,
            TextsMsg::Apply {
                on: crate::editor::texts::msg::On::Shown,
                command,
                scroll: crate::editor::texts::msg::ScrollAfter::Reveal,
            },
        );
        h.replies();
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

    /// Текст закрыт, пока поток разбирал набранное после Ctrl+P: цвета отброшены.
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
