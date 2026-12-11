//! C14 "Иерархия типов": правка - `Fact::Edited` -> `Hints` спрашивает `Servers` о структуре
//! файла; ответ о ней - `NavMsg::Outlined` -> `Nav`: знаки у методов и вопросы `Servers` о шагах
//! иерархии по билетам, ответы - знаки заново. Подложного сервера в обвязке нет до Т7а
//! (`Scene::server`): вопрос о структуре ждёт у `Servers`, ответов о структуре и иерархии не
//! построить - трассу держит храповик К11.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::texts::msg::{On, ScrollAfter, TextsMsg};

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    const TRACE: &str = r#"
- to(Keymap, Texts, "Apply")
  - to(Texts, Notice, "Clear")
  - fact(Texts, "Edited")
    - spawn(Parse, "подсветка")
  - fact(Texts, "Caret")
"#;

    /// Показан `.php` с классом, чей родитель в проекте; без серверов, git, подсказок в коде.
    fn scene(s: Scene) -> Scene {
        let child = "<?php\nclass C extends B\n{\n    function run() {}\n}\n";
        let parent = "<?php\nclass B\n{\n    function run() {}\n}\n";
        (s.project(&[("C.php", child), ("B.php", parent)]))
            .settings("inlay_hints = off\n")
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

    #[test]
    fn trace() {
        scenario!(C14, scene: scene, steps: duplicate).expect_trace(TRACE);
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
