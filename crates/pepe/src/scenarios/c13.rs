//! C13 "Замечания, проверки, исправления": Alt+Enter - `DiagMsg::OfferFixes` -> вопрос
//! `Servers` по билету; замечания сервера - `DiagMsg::Diagnosed`; затихший набор - срок
//! "проверка" -> поток "проверки" -> `Checked`. Подложного сервера в обвязке нет до Т7а
//! (`Scene::server`): `Servers` отказывает сразу, ответы сервера (`reply(Servers, "Reply")`) не
//! построить - трассы 1 и 2 держит храповик К11.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::config::msg::ConfigMsg;
    use crate::lang::diag::msg::{DiagMsg, Problem};

    /// Поток проверок в трассе.
    const CHECKS: &str = "проверки";
    /// Поток записи настроек в трассе.
    const WRITE: &str = "запись настроек";

    const TRACE_1: &str = r#"
- to(Keymap, Diag, "OfferFixes")
  - to(Diag, Servers, "Ask")
    - to(Servers, Diag, "Answered")
      - to(Diag, Nav, "Tip")
"#;

    const TRACE_2: &str = r#"
- to(Servers, Diag, "Diagnosed")
"#;

    const TRACE_3: &str = r#"
- deadline(Diag, "проверка")
  - spawn(Diag, "проверки")
- reply(Diag, "Checked")
"#;

    /// Показан `.rs`; без серверов, git, проверок.
    fn scene(s: Scene) -> Scene {
        s.project(&[("a.rs", "fn a() {\n    b();\n}\n")])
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
    }

    fn diagnosed(h: &mut Harness) {
        let file = h.path("a.rs");
        let problems = vec![Problem::noted("x", 1, 4, "м")];
        let server = 1;
        h.send(
            Part::Servers,
            DiagMsg::Diagnosed {
                server,
                file,
                problems,
            },
        );
    }

    fn quiet(h: &mut Harness) {
        h.advance(std::time::Duration::from_secs(1));
        h.run(Part::Diag, CHECKS);
    }

    #[test]
    fn trace_1() {
        scenario!(C13, scene: scene, steps: fixes).expect_trace(TRACE_1);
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
