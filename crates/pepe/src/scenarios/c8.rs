//! C8 "Правка текста и разлёт": клавиша (старый путь, `legacy("клавиша")`, Т20а) ->
//! `TextsMsg::Apply { on: Shown }` -> `Texts`: строка статуса гаснет, `Fact::Edited` -> держатели
//! копий сдвигают своё по `changes` (`Lang`: цвета, токены, отметки строк; разбор - своим потоком
//! подсветки, ответ `LangMsg::Highlighted`; `Servers`: текст серверу), `Fact::Caret` -> набор:
//! дополнение (мост Т9б), знак вызова (мост Т9а). `Parse` и `Hints` протокола - пока `Lang` (Т24а).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::texts::msg::TextsMsg;

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - fact(Цикл, "Acted")
    ///   - to(Цикл, Keymap, "Key")
    ///     - ..
    /// - legacy("дополнение")
    const TRACE_1: &str = r#"
- legacy("клавиша")
  - to(Цикл, Texts, "Apply")
    - to(Texts, Notice, "Clear")
    - fact(Texts, "Edited")
    - fact(Texts, "Caret")
      - legacy("дополнение")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - fact(Цикл, "Acted")
    ///   - to(Цикл, Keymap, "Key")
    ///     - ..
    /// - legacy("подсказка параметров")
    /// - legacy("дополнение")
    const TRACE_2: &str = r#"
- legacy("клавиша")
  - to(Цикл, Texts, "Apply")
    - to(Texts, Notice, "Clear")
    - fact(Texts, "Edited")
      - spawn(Lang, "подсветка")
    - fact(Texts, "Caret")
      - legacy("подсказка параметров")
      - legacy("дополнение")
- reply(Lang, "Highlighted")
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
        h.run(Part::Lang, HIGHLIGHT);
    }

    /// Текст закрыт, пока поток его разбирал: цвета отброшены.
    fn closed(h: &mut Harness) {
        h.key("B");
        let held = h.hold(Part::Lang, HIGHLIGHT);
        let path = h.path("a.rs");
        h.send(Part::Guard, TextsMsg::Drop(vec![path]));
        h.late_reply(held);
    }

    fn fall(h: &mut Harness) {
        h.panic_in(Part::Lang, Step::Fact("Edited"));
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
    fn panic_on_edited_resets_lang_and_copies_agree() {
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
            h.lose(Part::Lang, HIGHLIGHT);
        };
        let h = scenario!(C8, scene: colored, steps: lose);
        assert!(h.jobs().is_empty());
    }
}
