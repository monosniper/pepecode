//! C12 "Дополнение": набор в тексте - `Fact::Caret` с `cause: Typed` -> `Hints` спрашивает
//! `Servers` о вариантах по билету; ответ - список у `Popup` по вопросу `Hints`; Tab - выбор
//! `Answer::Chosen`, вставка правкой `TextsMsg::Apply`, курсор после неё - на `Fact::Caret`
//! правки. Сервер - подложной обвязки (`Scene::server`).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, fake::Replies, scenario};
    use crate::chrome::popup::msg::{MenuKey, PopupMsg};
    use crate::editor::texts::msg::{On, ScrollAfter, TextsMsg};

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    const TRACE: &str = r#"
- to(Keymap, Texts, "Apply")
  - to(Texts, Notice, "Clear")
  - fact(Texts, "Edited")
    - spawn(Parse, "подсветка")
  - fact(Texts, "Caret")
    - to(Hints, Servers, "Ask")
    - to(Hints, Servers, "Ask")
      - to(Servers, Hints, "Answered")
- reply(Servers, "Reply")
  - to(Servers, Hints, "Answered")
    - to(Hints, Popup, "Show")
- to(Keymap, Popup, "Key")
  - to(Popup, Hints, "Answered")
    - to(Hints, Texts, "Apply")
      - to(Texts, Notice, "Clear")
      - fact(Texts, "Edited")
      - fact(Texts, "Caret")
        - to(Hints, Texts, "Apply")
          - to(Texts, Notice, "Clear")
"#;

    /// Сервер TypeScript: параметры вызова по "(", структура файла; на дополнение - один
    /// вариант без места курсора внутри.
    fn server() -> Replies {
        let capabilities = serde_json::json!({"capabilities": {
            "signatureHelpProvider": {"triggerCharacters": ["("]},
            "completionProvider": {"triggerCharacters": ["."]},
            "documentSymbolProvider": true,
        }});
        let items = serde_json::json!([{"label": "length", "kind": 10}]);

        (Replies::new().on("initialize", capabilities)).on("textDocument/completion", items)
    }

    /// Показан `.ts`, курсор в конце слова; сервер TypeScript - своя команда, готов и знает
    /// текст; подсказки в коде выключены, подсказки параметров и списка нет, строка поиска
    /// закрыта, без git.
    fn scene(s: Scene) -> Scene {
        (s.project(&[("a.ts", "a\n")]))
            .settings("server.typescript = tsls --stdio\ninlay_hints = off\n")
            .server("typescript", server())
            .open("a.ts")
            .pressed("End")
    }

    /// Набор "." от `Keymap`.
    fn dot(h: &mut Harness) {
        let command = pepe_core::Command::Type(".".into());
        let (on, scroll) = (On::Shown, ScrollAfter::Reveal);
        h.send(
            Part::Keymap,
            TextsMsg::Apply {
                on,
                command,
                scroll,
            },
        );
    }

    /// Tab открытого списка.
    fn tab(h: &mut Harness) {
        let key = MenuKey {
            act: Some(pepe_ui::keys::Act::CompletionInsert),
            stroke: None,
            text: None,
            repeat: false,
            held: false,
            shift: false,
        };
        h.send(Part::Keymap, PopupMsg::Key(key));
    }

    /// Набор ".", ответ сервера, Tab.
    fn chosen(h: &mut Harness) {
        dot(h);
        h.replies();
        tab(h);
    }

    #[test]
    fn trace() {
        let h = scenario!(C12, scene: scene, steps: chosen);
        h.expect_trace(TRACE);
        assert!(h.view::<crate::chrome::popup::Popup>().menu().is_none());
    }

    /// Текст закрыт, пока поток разбирал набор: цвета отброшены, список остаётся без правки.
    #[test]
    fn colors_of_a_text_closed_while_the_list_is_open_are_dropped() {
        let closed = |h: &mut Harness| {
            dot(h);
            let held = h.hold(Part::Parse, HIGHLIGHT);
            h.replies();
            let path = h.path("a.ts");
            h.send(Part::Guard, TextsMsg::Drop(vec![path]));
            h.late_reply(held);
        };
        scenario!(C12, scene: scene, steps: closed);
    }

    /// `Hints` упал на ответе о вариантах: списка нет, вопросы `Hints` забыты, копии сходятся;
    /// следующий набор открывает список.
    #[test]
    fn panic_on_the_completed_answer_resets_hints_and_copies_agree() {
        let fall = |h: &mut Harness| {
            dot(h);
            h.panic_in(Part::Hints, Step::Msg("Answered"));
            h.replies();
            assert!(h.view::<crate::chrome::popup::Popup>().menu().is_none());
            let command = pepe_core::Command::Type("l".into());
            let (on, scroll) = (On::Shown, ScrollAfter::Reveal);
            h.send(
                Part::Keymap,
                TextsMsg::Apply {
                    on,
                    command,
                    scroll,
                },
            );
            h.replies();
            assert!(h.view::<crate::chrome::popup::Popup>().menu().is_some());
        };
        scenario!(C12, scene: scene, steps: fall).copies_agree();
    }
}
