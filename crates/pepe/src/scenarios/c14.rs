//! C14 "Иерархия типов": правка - `Fact::Edited` -> `Hints` спрашивает `Servers` о структуре
//! файла; ответ о ней - `NavMsg::Outlined` -> `Nav`: знаки у методов и вопросы `Servers` о шагах
//! иерархии по билетам, ответы - знаки заново. Сервер - подложной обвязки (`Scene::server`):
//! текст и вопрос о структуре он получает после паузы набора (срок `Servers` без записи).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, fake::Replies, scenario};
    use crate::editor::texts::msg::{On, ScrollAfter, TextsMsg};

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    const TRACE: &str = r#"
- to(Keymap, Texts, "Apply")
  - to(Texts, Notice, "Clear")
  - fact(Texts, "Edited")
    - spawn(Parse, "подсветка")
    - to(Hints, Servers, "Ask")
  - fact(Texts, "Caret")
- reply(Servers, "Reply")
  - to(Servers, Hints, "Answered")
    - to(Hints, Nav, "Outlined")
      - to(Nav, Servers, "Ask")
        - to(Servers, Nav, "Answered")
- reply(Servers, "Reply")
  - to(Servers, Nav, "Answered")
"#;

    /// Сервер PHP: структура - класс `C` с методом `run`; для иерархии класс - не тип (ответ
    /// пуст).
    fn server() -> Replies {
        let capabilities = serde_json::json!({"capabilities": {
            "documentSymbolProvider": true,
            "typeHierarchyProvider": true,
        }});
        let at = |line, character| serde_json::json!({"line": line, "character": character});
        let span =
            |line, from, to| serde_json::json!({"start": at(line, from), "end": at(line, to)});
        let method = serde_json::json!({"name": "run", "kind": 6,
            "range": {"start": at(4, 4), "end": at(4, 21)}, "selectionRange": span(4, 13, 16)});
        let class = serde_json::json!([{"name": "C", "kind": 5,
            "range": {"start": at(2, 0), "end": at(5, 1)}, "selectionRange": span(2, 6, 7),
            "children": [method]}]);

        (Replies::new().on("initialize", capabilities))
            .on("textDocument/documentSymbol", class)
            .on("textDocument/prepareTypeHierarchy", serde_json::json!(null))
    }

    /// Показан `.php` с классом, чей родитель в проекте; сервер PHP - своя команда, готов;
    /// без git, подсказок в коде.
    fn scene(s: Scene) -> Scene {
        let child = "<?php\nclass C extends B\n{\n    function run() {}\n}\n";
        let parent = "<?php\nclass B\n{\n    function run() {}\n}\n";
        (s.project(&[("C.php", child), ("B.php", parent)]))
            .settings("server.php = intelephense --stdio\ninlay_hints = off\n")
            .server("php", server())
            .open("C.php")
    }

    /// Правка без набора: копия строки.
    fn duplicate(h: &mut Harness) {
        h.send(
            Part::Keymap,
            TextsMsg::Apply {
                on: On::Shown,
                command: pepe_core::Command::Duplicate,
                scroll: ScrollAfter::Reveal,
            },
        );
    }

    /// Правка, пауза набора, ответы сервера.
    fn edit(h: &mut Harness) {
        duplicate(h);
        h.advance(crate::lsp::language_servers::TYPING);
        h.replies();
    }

    #[test]
    fn trace() {
        scenario!(C14, scene: scene, steps: edit).expect_trace(TRACE);
    }

    /// Текст закрыт, пока поток разбирал правку: цвета отброшены, знаков и вопросов о нём нет.
    #[test]
    fn colors_of_a_text_closed_after_an_edit_are_dropped() {
        let closed = |h: &mut Harness| {
            duplicate(h);
            let held = h.hold(Part::Parse, HIGHLIGHT);
            let path = h.path("C.php");
            h.send(Part::Guard, TextsMsg::Drop(vec![path]));
            h.late_reply(held);
        };
        scenario!(C14, scene: scene, steps: closed);
    }

    /// `Nav` упал на правке: знаки остаются, копии сходятся.
    #[test]
    fn panic_on_edited_resets_nav_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Nav, Step::Fact("Edited"));
            duplicate(h);
            h.run_all();
        };
        scenario!(C14, scene: scene, steps: fall).copies_agree();
    }
}
