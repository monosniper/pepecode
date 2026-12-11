//! C9 "Языковой сервер": текст языка открыт - `Servers` на `Fact::Opened` готовит его сервер:
//! запись реестра без установки - свой поток "сервер языка", `Provided` - процесс сервера (поток
//! "языковой сервер") и `Initialize`; сервер ставит редактор - сначала вопрос `Need`. Сервер -
//! подложной обвязки (`Scene::server`).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, fake::Replies, scenario};
    use crate::editor::texts::msg::{How, TextsMsg};

    /// Потоки в трассе.
    const READ: &str = "открытие файла";
    const HIGHLIGHT: &str = "подсветка";
    const PROVIDE: &str = "сервер языка";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("экран настроек")
    /// - legacy("указатель")
    /// - legacy("предпросмотр")
    /// - legacy("предпросмотр поиска")
    const TRACE_1: &str = r#"
- to(Files, Texts, "Open")
  - to(Texts, Panes, "Focus")
  - to(Texts, Busy, "Begin")
  - spawn(Texts, "открытие файла")
- reply(Texts, "Loaded")
  - to(Texts, Busy, "End")
  - to(Texts, Disk, "Stamp")
  - fact(Texts, "Opened")
    - spawn(Parse, "подсветка")
    - to(Hints, Servers, "Ask")
    - to(Servers, Busy, "Begin")
    - spawn(Servers, "сервер языка")
  - to(Texts, Panes, "Put")
    - legacy("экран настроек")
    - fact(Panes, "Shown")
      - fact(Texts, "Caret")
    - legacy("указатель")
    - legacy("предпросмотр")
  - legacy("предпросмотр поиска")
- reply(Parse, "Highlighted")
- reply(Servers, "Provided")
  - to(Servers, Busy, "End")
  - spawn(Servers, "языковой сервер")
- reply(Servers, "Reply")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("экран настроек")
    /// - legacy("указатель")
    /// - legacy("предпросмотр")
    /// - legacy("предпросмотр поиска")
    const TRACE_2: &str = r#"
- to(Files, Texts, "Open")
  - to(Texts, Panes, "Focus")
  - to(Texts, Busy, "Begin")
  - spawn(Texts, "открытие файла")
- reply(Texts, "Loaded")
  - to(Texts, Busy, "End")
  - to(Texts, Disk, "Stamp")
  - fact(Texts, "Opened")
    - spawn(Parse, "подсветка")
    - to(Hints, Servers, "Ask")
    - to(Servers, Need, "Server")
      - to(Need, Servers, "Answered")
        - to(Servers, Busy, "Begin")
        - spawn(Servers, "сервер языка")
  - to(Texts, Panes, "Put")
    - legacy("экран настроек")
    - fact(Panes, "Shown")
      - fact(Texts, "Caret")
    - legacy("указатель")
    - legacy("предпросмотр")
  - legacy("предпросмотр поиска")
"#;

    /// Ответ сервера на `initialize`: из возможностей - структура файла.
    fn initialize() -> Replies {
        let capabilities = serde_json::json!({"capabilities": {"documentSymbolProvider": true}});

        Replies::new().on("initialize", capabilities)
    }

    /// Проект без git с `.rs`, до открытия ничего не показано; сервер Rust - своя команда (в реестре без установки),
    /// подложной; подсказки в коде выключены.
    fn rust(s: Scene) -> Scene {
        (s.settings("server.rust = rust-analyzer\ninlay_hints = off\n"))
            .project(&[("a.rs", "fn a() {}\n")])
            .server("rust", initialize())
    }

    /// Проект без git с `.ts`, до открытия ничего не показано: сервер ставит редактор, установка разрешена раньше, окружение
    /// проверено, инструменты есть; подсказки в коде выключены.
    fn typescript(s: Scene) -> Scene {
        (s.settings("inlay_hints = off\n"))
            .project(&[("b.ts", "let b = 1;\n")])
            .tools(&["node", "npm"])
            .allow("typescript-language-server")
            .server("typescript", initialize())
    }

    fn open(h: &mut Harness, path: &str) {
        let (path, how) = (h.path(path), How::default());
        h.send(
            Part::Files,
            TextsMsg::Open {
                path,
                at: None,
                how,
            },
        );
    }

    /// `.rs` из дерева, ответы потоков по порядку: чтение, подсветка, сервер языка, `Initialize`.
    fn start(h: &mut Harness) {
        open(h, "a.rs");
        h.run(Part::Texts, READ);
        h.run(Part::Parse, HIGHLIGHT);
        h.run(Part::Servers, PROVIDE);
        h.replies();
    }

    fn ask(h: &mut Harness) {
        open(h, "b.ts");
        h.run(Part::Texts, READ);
    }

    #[test]
    fn trace_1() {
        scenario!(C9, scene: rust, steps: start).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        scenario!(C9, scene: typescript, steps: ask).expect_trace(TRACE_2);
    }

    /// Текст закрыт, пока поток разбирал его: цвета отброшены, сервер готовится дальше.
    #[test]
    fn colors_of_a_text_closed_while_its_server_prepares_are_dropped() {
        let closed = |h: &mut Harness| {
            open(h, "a.rs");
            h.run(Part::Texts, READ);
            let held = h.hold(Part::Parse, HIGHLIGHT);
            let path = h.path("a.rs");
            h.send(Part::Guard, TextsMsg::Drop(vec![path]));
            h.late_reply(held);
        };
        scenario!(C9, scene: rust, steps: closed);
    }

    /// `Servers` упал на готовой команде: повтор текстов только ему - сервер языка готовится
    /// снова, копии сходятся.
    #[test]
    fn panic_on_provided_resets_servers_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Servers, Step::Msg("Provided"));
            start(h);
        };
        scenario!(C9, scene: rust, steps: fall).copies_agree();
    }
}
