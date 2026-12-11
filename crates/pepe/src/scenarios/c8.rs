//! C8 "Правка текста и разлёт": клавиша (`Keymap`, C26) -> `TextsMsg::Apply { on: Shown }` ->
//! `Texts`: строка статуса гаснет, `Fact::Edited` -> держатели копий сдвигают своё по `changes`
//! (`Parse`: цвета, токены, свёртки; разбор - своим потоком подсветки, ответ
//! `ParseMsg::Highlighted`; `Nav`, `Hints`, `Diag`, `Vcs`: знаки, подсказки в коде, замечания,
//! авторы строк; `Servers`: текст серверу), `Fact::Caret` -> `Hints`: дополнение (мост Т9б),
//! знак вызова - вопрос `Servers` о параметрах (без сервера - отказ сразу).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::texts::msg::TextsMsg;

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("дополнение")
    const TRACE_1: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Texts, "Apply")
    - to(Texts, Notice, "Clear")
    - fact(Texts, "Edited")
    - fact(Texts, "Caret")
      - legacy("дополнение")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("дополнение")
    const TRACE_2: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Texts, "Apply")
    - to(Texts, Notice, "Clear")
    - fact(Texts, "Edited")
      - spawn(Parse, "подсветка")
    - fact(Texts, "Caret")
      - legacy("дополнение")
      - to(Hints, Servers, "Ask")
        - to(Servers, Hints, "Answered")
- reply(Parse, "Highlighted")
"#;

    /// Показан `.txt`: язык не определён, без серверов, git, проверок, предпросмотра, строк
    /// ввода, подсказок.
    fn plain(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")]).open("a.txt")
    }

    /// Показан `.rs` с подсветкой; без серверов, git, проверок, подсказок.
    fn colored(s: Scene) -> Scene {
        s.project(&[("a.rs", "fn a() {}\n")]).open("a.rs")
    }

    fn typed(h: &mut Harness) {
        h.key("B");
    }

    fn typed_and_colored(h: &mut Harness) {
        h.key("B");
        h.run(Part::Parse, HIGHLIGHT);
    }

    /// Текст закрыт, пока поток его разбирал: цвета отброшены.
    fn closed(h: &mut Harness) {
        h.key("B");
        let held = h.hold(Part::Parse, HIGHLIGHT);
        let path = h.path("a.rs");
        h.send(Part::Guard, TextsMsg::Drop(vec![path]));
        h.late_reply(held);
    }

    fn fall(h: &mut Harness) {
        h.panic_in(Part::Parse, Step::Fact("Edited"));
        h.key("B");
        h.run_all();
    }

    #[test]
    fn trace_1() {
        scenario!(C8, scene: plain, steps: typed).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        scenario!(C8, scene: colored, steps: typed_and_colored).expect_trace(TRACE_2);
    }

    #[test]
    fn colors_of_a_closed_text_are_dropped() {
        scenario!(C8, scene: colored, steps: closed);
    }

    #[test]
    fn panic_on_edited_resets_parse_and_copies_agree() {
        scenario!(C8, scene: colored, steps: fall).copies_agree();
    }

    #[test]
    fn panic_on_apply_resets_texts_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Texts, Step::Msg("Apply"));
            h.key("B");
            h.run_all();
        };
        scenario!(C8, scene: colored, steps: fall).copies_agree();
    }

    #[test]
    fn fallen_highlighting_thread_fails_without_a_new_thread() {
        let lose = |h: &mut Harness| {
            h.key("B");
            h.lose(Part::Parse, HIGHLIGHT);
        };
        let h = scenario!(C8, scene: colored, steps: lose);
        assert!(h.jobs().is_empty());
    }
}
