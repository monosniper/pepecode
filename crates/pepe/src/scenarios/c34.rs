//! C34 "Назад/вперёд": Alt+стрелка - `HistoryMsg::Step` от `Keymap`; `History` шагает от копии
//! показанного места (`Shown`, `Caret`) и открывает место шага `TextsMsg::Open` без записи
//! ухода. Получатели `Shown` - мосты Т15в, Т21в, Т16в, как в C2.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::texts::msg::TextsMsg;

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`.
    /// - legacy("экран настроек")
    /// - legacy("указатель")
    /// - legacy("предпросмотр")
    const TRACE: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, History, "Step")
    - to(History, Texts, "Open")
      - to(Texts, Panes, "Focus")
      - to(Texts, Panes, "Put")
        - legacy("экран настроек")
        - fact(Panes, "Shown")
          - fact(Texts, "Caret")
        - legacy("указатель")
        - legacy("предпросмотр")
"#;

    /// Два `.txt` в одной панели, показан `b.txt`, уход с `a.txt` в истории; без git, серверов,
    /// строк ввода.
    fn scene(s: Scene) -> Scene {
        s.project(&[("a.txt", "а"), ("b.txt", "б")])
            .open("a.txt")
            .open("b.txt")
    }

    fn back(h: &mut Harness) {
        h.key("Alt+Left");
    }

    #[test]
    fn trace() {
        scenario!(C34, scene: scene, steps: back).expect_trace(TRACE);
    }

    /// Подсветка набранного в `b.rs` ждёт; шаг назад к `a.txt`, `b.rs` закрыт: цвета закрытого
    /// текста отброшены.
    #[test]
    fn colors_of_a_text_closed_after_a_step_back_are_dropped() {
        let closed = |h: &mut Harness| {
            h.key("B");
            let held = h.hold(Part::Parse, HIGHLIGHT);
            back(h);
            let path = h.path("b.rs");
            h.send(Part::Guard, TextsMsg::Drop(vec![path]));
            h.late_reply(held);
        };
        let scene = |s: Scene| {
            s.project(&[("a.txt", "а"), ("b.rs", "fn b() {}\n")])
                .open("a.txt")
                .open("b.rs")
        };
        scenario!(C34, scene: scene, steps: closed);
    }

    /// `History` упал на шаге: перехода нет, пути остались; место показанного вернул повтор, и
    /// следующий шаг идёт к `a.txt`.
    #[test]
    fn panic_on_step_keeps_the_way_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::History, Step::Msg("Step"));
            back(h);
            back(h);
        };
        let h = scenario!(C34, scene: scene, steps: fall);
        let shown = h.view::<crate::editor::Texts>().shown();
        let path = shown.map(|editor| editor.buffer().path().to_owned());
        assert_eq!(path, Some(h.path("a.txt")));
        h.copies_agree();
    }
}
