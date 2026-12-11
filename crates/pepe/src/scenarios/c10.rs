//! C10 "Переход к определению, ссылкам": Ctrl+B - `NavMsg::FollowLink` от `Keymap` -> `Nav` по
//! своим копиям показанного текста и курсора: вопрос `Servers` о местах по билету с правом
//! второго ответа. Подложного сервера в обвязке нет до Т7а (`Scene::server`): команды сервера
//! нет - вопрос ждёт её (сервер уже готовится с открытия), право второго ответа - отказ; ответ
//! о местах, список у `Popup` и выбор места не построить - трассу держит храповик К11.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::texts::msg::TextsMsg;
    use crate::lang::nav::msg::NavMsg;

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    const TRACE: &str = r#"
- to(Keymap, Nav, "FollowLink")
  - to(Nav, Servers, "Ask")
    - to(Servers, Nav, "Answered")
"#;

    /// Показан `.rs` с вызовом, курсор - в начале; без серверов, git, проверок, подсказок.
    fn scene(s: Scene) -> Scene {
        s.project(&[("a.rs", "fn a() {}\nfn b() {\n    a();\n}\n")])
            .open("a.rs")
    }

    fn follow(h: &mut Harness) {
        h.send(Part::Keymap, NavMsg::FollowLink);
    }

    #[test]
    fn trace() {
        scenario!(C10, scene: scene, steps: follow).expect_trace(TRACE);
    }

    /// Текст закрыт после Ctrl+B, пока поток разбирал набранное: цвета отброшены, вопрос о
    /// местах ждёт сервера без ответа.
    #[test]
    fn colors_of_a_text_closed_after_ctrl_b_are_dropped() {
        let closed = |h: &mut Harness| {
            follow(h);
            h.key("B");
            let held = h.hold(Part::Parse, HIGHLIGHT);
            let path = h.path("a.rs");
            h.send(Part::Guard, TextsMsg::Drop(vec![path]));
            h.late_reply(held);
        };
        scenario!(C10, scene: scene, steps: closed);
    }

    /// `Nav` упал на Ctrl+B: вопроса нет, следующий Ctrl+B идёт как обычно; копии сходятся.
    #[test]
    fn panic_on_follow_link_resets_nav_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Nav, Step::Msg("FollowLink"));
            follow(h);
            follow(h);
        };
        scenario!(C10, scene: scene, steps: fall).copies_agree();
    }
}
