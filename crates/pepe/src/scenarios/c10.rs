//! C10 "Переход к определению, ссылкам": Ctrl+B - `NavMsg::FollowLink` от `Keymap` -> `Nav` по
//! своим копиям показанного текста и курсора: вопрос `Servers` о местах, ответ сервера - `Nav`,
//! список мест у `Popup`, выбор места - `TextsMsg::Open`. Сервер - подложной обвязки
//! (`Scene::server`); указателя в обвязке нет до Т21а: щелчок - сообщение от имени `Mouse`.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, fake::Replies, scenario};
    use crate::chrome::popup::msg::PopupMsg;
    use crate::editor::texts::msg::TextsMsg;
    use crate::lang::nav::msg::NavMsg;

    /// Потоки в трассе.
    const HIGHLIGHT: &str = "подсветка";
    const LINES: &str = "строки мест";
    const COLORS: &str = "цвета файлов";

    const TRACE: &str = r#"
- to(Keymap, Nav, "FollowLink")
  - to(Nav, Servers, "Ask")
    - to(Servers, Nav, "Answered")
    - to(Servers, Busy, "Set")
- reply(Servers, "Reply")
  - to(Servers, Nav, "Answered")
    - spawn(Nav, "строки мест")
    - to(Nav, Popup, "Show")
  - to(Servers, Busy, "Set")
- reply(Nav, "PlaceLines")
  - to(Nav, Popup, "Reload")
  - to(Nav, Parse, "Color")
    - spawn(Parse, "цвета файлов")
- reply(Parse, "FileColored")
  - to(Parse, Search, "Colored")
  - to(Parse, Popup, "Recolor")
- to(Mouse, Popup, "Press")
  - to(Popup, Nav, "Answered")
    - to(Nav, Texts, "Open")
      - to(Texts, History, "Left")
      - to(Texts, Panes, "Focus")
      - to(Texts, Busy, "Begin")
      - spawn(Texts, "открытие файла")
"#;

    /// Сервер Rust: определение - два места в `b.rs` проекта.
    fn server() -> Replies {
        let capabilities = serde_json::json!({"capabilities": {"definitionProvider": true}});
        let at = |line| {
            let range = serde_json::json!({"start": {"line": line, "character": 10},
                "end": {"line": line, "character": 11}});
            serde_json::json!({"uri": "file://<проект>/b.rs", "range": range})
        };
        let places = serde_json::json!([at(1), at(4)]);

        (Replies::new().on("initialize", capabilities)).on("textDocument/definition", places)
    }

    /// Показан `.rs` с вызовом, курсор - в начале; `b.rs` не открыт, его подсветки нет; сервер
    /// Rust готов; без git, проверок, подсказок в коде; строка поиска закрыта.
    fn scene(s: Scene) -> Scene {
        let b = "fn x() {\n    super::a();\n}\nfn y() {\n    super::a();\n}\n";
        (s.settings("server.rust = rust-analyzer\ninlay_hints = off\n"))
            .project(&[("a.rs", "fn a() {}\nfn b() {\n    a();\n}\n"), ("b.rs", b)])
            .server("rust", server())
            .open("a.rs")
    }

    fn follow(h: &mut Harness) {
        h.send(Part::Keymap, NavMsg::FollowLink);
        h.replies();
    }

    /// Ctrl+B, строки и цвета мест, щелчок по первому; ответ чтения `b.rs` не доставляется.
    fn choose(h: &mut Harness) {
        follow(h);
        h.run(Part::Nav, LINES);
        h.run(Part::Parse, COLORS);
        let spot = crate::paint::PopupSpot::Row(0);
        h.send(Part::Mouse, PopupMsg::Press { spot, aside: false });
    }

    #[test]
    fn trace() {
        scenario!(C10, scene: scene, steps: choose).expect_trace(TRACE);
    }

    /// Текст закрыт после Ctrl+B (ответа сервера ещё нет), пока поток разбирал набранное: цвета
    /// отброшены.
    #[test]
    fn colors_of_a_text_closed_after_ctrl_b_are_dropped() {
        let closed = |h: &mut Harness| {
            h.send(Part::Keymap, NavMsg::FollowLink);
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
