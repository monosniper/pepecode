//! C13 "Замечания, проверки, исправления": Alt+Enter - `DiagMsg::OfferFixes` -> вопрос
//! `Servers` по билету, список исправлений у `Popup`, выбор - правка; замечания сервера -
//! `DiagMsg::Diagnosed`; затихший набор - срок "проверка" -> поток "проверки" -> `Checked`.
//! Сервер - подложной обвязки (`Scene::server`, `Harness::say`).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, fake::Replies, scenario};
    use crate::chrome::popup::msg::{MenuKey, PopupMsg};
    use crate::config::msg::ConfigMsg;
    use crate::editor::texts::msg::Placement;
    use crate::lang::diag::msg::DiagMsg;

    /// Поток проверок в трассе.
    const CHECKS: &str = "проверки";
    /// Поток записи настроек в трассе.
    const WRITE: &str = "запись настроек";

    const TRACE_1: &str = r#"
- to(Keymap, Diag, "OfferFixes")
  - to(Diag, Servers, "Ask")
- reply(Servers, "Reply")
  - to(Servers, Diag, "Answered")
    - to(Diag, Popup, "Show")
- to(Keymap, Popup, "Key")
  - to(Popup, Diag, "Answered")
    - to(Diag, Texts, "Apply")
      - to(Texts, Notice, "Clear")
      - fact(Texts, "Edited")
        - spawn(Parse, "подсветка")
        - to(Hints, Servers, "Ask")
      - fact(Texts, "Caret")
"#;

    const TRACE_2: &str = r#"
- reply(Servers, "Reply")
  - to(Servers, Diag, "Diagnosed")
"#;

    const TRACE_3: &str = r#"
- deadline(Diag, "проверка")
  - spawn(Diag, "проверки")
- reply(Diag, "Checked")
"#;

    /// Место `line`:`from`-`to` в ответе сервера.
    fn span(line: u32, from: u32, to: u32) -> serde_json::Value {
        serde_json::json!({"start": {"line": line, "character": from},
            "end": {"line": line, "character": to}})
    }

    /// Замечание сервера о вызове `b` в `a.rs`.
    fn problems() -> serde_json::Value {
        let problem = serde_json::json!({"range": span(1, 4, 5), "severity": 1,
            "message": "не найдено b"});
        let params = serde_json::json!({"uri": "file://<проект>/a.rs", "diagnostics": [problem]});

        serde_json::json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics",
            "params": params})
    }

    /// Сервер Rust: замечание при открытии файла; исправление - правка в самом действии и только
    /// в этом файле.
    fn server() -> Replies {
        let capabilities = serde_json::json!({"capabilities": {"codeActionProvider": true}});
        let insert = serde_json::json!({"range": span(0, 0, 0), "newText": "fn b() {}\n"});
        let edit = serde_json::json!({"changes": {"file://<проект>/a.rs": [insert]}});
        let fix = serde_json::json!([{"title": "Объявить b", "kind": "quickfix", "edit": edit}]);

        (Replies::new().on("initialize", capabilities))
            .on("textDocument/didOpen", problems())
            .on("textDocument/codeAction", fix)
    }

    /// Показан `.rs`, курсор - у замечания сервера; сервер Rust готов; без git, своих проверок,
    /// подсказок в коде.
    fn scene(s: Scene) -> Scene {
        let at = pepe_core::Cursor { line: 1, column: 4 };
        let placement = Placement {
            carets: vec![(at, at)],
            top: (pepe_core::Cursor { line: 0, column: 0 }, 0.0),
            left: 0.0,
            folds: Vec::new(),
        };
        (s.settings("server.rust = rust-analyzer\ninlay_hints = off\n"))
            .project(&[("a.rs", "fn a() {\n    b();\n}\n")])
            .server("rust", server())
            .placement("a.rs", placement)
            .open("a.rs")
    }

    /// Проект со своей проверкой `.php`, область - правленые файлы; показанный `.php` правлен.
    fn checking(s: Scene) -> Scene {
        s.settings("check.lint = true\ncheck.lint.files = php\n")
            .project(&[("a.php", "<?php\n")])
            .open("a.php")
            .edited("a.php", "<?php\n$a = 1;\n")
    }

    fn fixes(h: &mut Harness) {
        h.send(Part::Keymap, DiagMsg::OfferFixes);
        h.replies();
    }

    /// Alt+Enter, выбор Enter.
    fn fix(h: &mut Harness) {
        fixes(h);
        let enter = MenuKey {
            act: Some(pepe_ui::keys::Act::ListAccept),
            stroke: None,
            text: None,
            repeat: false,
            held: false,
            shift: false,
        };
        h.send(Part::Keymap, PopupMsg::Key(enter));
    }

    fn diagnosed(h: &mut Harness) {
        h.say(problems());
    }

    fn quiet(h: &mut Harness) {
        h.advance(std::time::Duration::from_secs(1));
        h.run(Part::Diag, CHECKS);
    }

    #[test]
    fn trace_1() {
        scenario!(C13, scene: scene, steps: fix).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        scenario!(C13, scene: scene, steps: diagnosed).expect_trace(TRACE_2);
    }

    #[test]
    fn trace_3() {
        scenario!(C13, scene: checking, steps: quiet).expect_trace(TRACE_3);
    }

    /// Проверки сменились, пока шла проверка прежними: её итог отброшен.
    #[test]
    fn checks_of_former_settings_are_dropped() {
        let late = |h: &mut Harness| {
            h.advance(std::time::Duration::from_secs(1));
            let held = h.hold(Part::Diag, CHECKS);
            let scope = ("checks.scope".to_owned(), Some("project".to_owned()));
            h.send(Part::Chrome, ConfigMsg::Store(vec![scope]));
            h.run(Part::Disk, WRITE);
            h.late_reply(held);
        };
        scenario!(C13, scene: checking, steps: late);
    }

    /// `Diag` упал на замечаниях сервера: они не видны до следующих, копии сходятся.
    #[test]
    fn panic_on_diagnosed_resets_diag_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Diag, Step::Msg("Diagnosed"));
            diagnosed(h);
            diagnosed(h);
        };
        scenario!(C13, scene: scene, steps: fall).copies_agree();
    }

    /// Поток проверок упал: итог пустой, очередь идёт дальше.
    #[test]
    fn lost_checks_free_the_queue() {
        let lost = |h: &mut Harness| {
            h.advance(std::time::Duration::from_secs(1));
            h.lose(Part::Diag, CHECKS);
            h.key("B");
            h.advance(std::time::Duration::from_secs(1));
            assert!(h.jobs().iter().any(|job| job.name == CHECKS));
        };
        scenario!(C13, scene: checking, steps: lost);
    }
}
