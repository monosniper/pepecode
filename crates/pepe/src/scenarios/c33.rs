//! C33 "Буфер обмена": Ctrl+C/X/V показанного текста - вопрос `Board` (`BoardMsg::Copy`/`Paste`)
//! с билетом; вырезание - после ответа `Copied`, вставка - по ответу потока чтения в то же место.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    /// Поток чтения буфера в трассе.
    const READ: &str = "чтение буфера";

    const TRACE_1: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Texts, "Exchange")
    - to(Texts, Board, "Paste")
      - spawn(Board, "чтение буфера")
- reply(Board, "Got")
  - to(Board, Texts, "Answered")
    - to(Texts, Notice, "Clear")
    - fact(Texts, "Edited")
    - fact(Texts, "Caret")
"#;

    const TRACE_2: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Texts, "Exchange")
    - to(Texts, Board, "Copy")
      - to(Board, Texts, "Answered")
        - to(Texts, Notice, "Clear")
        - fact(Texts, "Edited")
        - fact(Texts, "Caret")
"#;

    /// Показан `.txt`, курсор не двигали; в буфере текст; без серверов.
    fn plain(s: Scene) -> Scene {
        (s.project(&[("a.txt", "текст\n")]))
            .open("a.txt")
            .clipboard("вставка ")
    }

    fn text(h: &Harness) -> String {
        let texts = h.view::<crate::editor::Texts>();

        texts
            .iter()
            .next()
            .expect("текст открыт")
            .buffer()
            .snapshot()
            .text()
    }

    /// Ctrl+V, поток чтения ответил: текст встал у курсора.
    #[test]
    fn trace_1() {
        let steps = |h: &mut Harness| {
            h.key("Ctrl+V");
            h.run(Part::Board, READ);
        };
        let h = scenario!(C33, scene: plain, steps: steps);
        h.expect_trace(TRACE_1);
        assert_eq!(text(&h), "вставка текст\n");
    }

    /// Ctrl+X при выделении: вырезано после записи в буфер.
    #[test]
    fn trace_2() {
        let scene = |s: Scene| plain(s).pressed("Ctrl+A");
        let h = scenario!(C33, scene: scene, steps: |h: &mut Harness| h.key("Ctrl+X"));
        h.expect_trace(TRACE_2);
        assert_eq!(text(&h), "");
        let board = h.view::<crate::editor::board::Board>();
        assert_eq!(board.text(), Some("текст\n"));
    }

    /// Ответ потока чтения после сброса `Texts`, просившего вставку: `Board` забыл вопрос, ответ
    /// отброшен.
    #[test]
    fn paste_after_the_asker_reset_is_dropped() {
        let steps = |h: &mut Harness| {
            h.key("Ctrl+V");
            let held = h.hold(Part::Board, READ);
            h.panic_in(Part::Texts, Step::Msg("Apply"));
            h.key("X");
            h.late_reply(held);
        };
        let h = scenario!(C33, scene: plain, steps: steps);
        assert_eq!(text(&h), "текст\n");
        h.copies_agree();
    }

    /// `Board` упал на ответе потока чтения: вставка не встала, `Texts` забыл билет, копии
    /// согласованы.
    #[test]
    fn panic_on_got_forgets_the_paste() {
        let steps = |h: &mut Harness| {
            h.key("Ctrl+V");
            h.panic_in(Part::Board, Step::Msg("Got"));
            h.run(Part::Board, READ);
        };
        let h = scenario!(C33, scene: plain, steps: steps);
        assert_eq!(text(&h), "текст\n");
        h.copies_agree();
    }
}
