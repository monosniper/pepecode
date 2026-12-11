//! C32 "Строка статуса": сообщения - `NoticeMsg` от любого, ход фоновой работы - `BusyMsg` с
//! заказчиком `by`. Нажатия мыши в обвязке нет до Т21а, правая кнопка и переключатели - старым
//! путём до Т21г: щелчок по сообщению о сбое и правую кнопку заменяют сообщения владельцам от
//! имени `Mouse` (храповики К11).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::chrome::popup::msg::PopupMsg;
    use crate::editor::panes::msg::PanesMsg;
    use crate::editor::texts::msg::{How, TextsMsg};

    /// Поток чтения файла в трассе.
    const READ: &str = "открытие файла";

    const TRACE_1: &str = r#"
- to(Mouse, Texts, "Open")
  - to(Texts, Panes, "Focus")
  - to(Texts, Busy, "Begin")
  - spawn(Texts, "открытие файла")
"#;

    const TRACE_2: &str = r#"
- to(Mouse, Panes, "TabMenu")
  - to(Panes, Popup, "Show")
- to(Mouse, Popup, "Close")
  - to(Popup, Panes, "Answered")
"#;

    /// Проект без текстов: журнала нет среди открытых.
    fn empty(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")])
    }

    /// Показан `.txt`, вкладка одна, меню нет.
    fn plain(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")]).open("a.txt")
    }

    /// Щелчок по сообщению о сбое: журнал открывается вкладкой.
    fn open_log(h: &mut Harness) {
        let path = h.path("pepe.log");
        let how = How::default();
        h.send(
            Part::Mouse,
            TextsMsg::Open {
                path,
                at: None,
                how,
            },
        );
    }

    /// Правая кнопка по вкладке - меню, ещё раз по ней же - меню закрыто.
    fn tab_menu(h: &mut Harness) {
        let at = (10.0, 10.0);
        h.send(Part::Mouse, PanesMsg::TabMenu { index: 0, at });
        h.send(Part::Mouse, PopupMsg::Close);
    }

    #[test]
    fn trace_1() {
        scenario!(C32, scene: empty, steps: open_log).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        scenario!(C32, scene: plain, steps: tab_menu).expect_trace(TRACE_2);
    }

    /// Журнал читается, `Texts` упал на другом открытии: открытия забыты, работа `Texts` снята,
    /// дочитанный журнал отброшен.
    #[test]
    fn log_read_after_texts_reset_is_dropped() {
        let late = |h: &mut Harness| {
            open_log(h);
            let held = h.hold(Part::Texts, READ);
            h.panic_in(Part::Texts, Step::Msg("Open"));
            let (path, how) = (h.path("a.txt"), How::default());
            h.send(
                Part::Files,
                TextsMsg::Open {
                    path,
                    at: None,
                    how,
                },
            );
            h.late_reply(held);
        };
        scenario!(C32, scene: empty, steps: late);
    }

    /// `Busy` упал на начале чтения журнала: знака чтения нет, журнал дочитан, его `End` отброшен.
    #[test]
    fn panic_on_begin_resets_busy_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Busy, Step::Msg("Begin"));
            open_log(h);
            h.run(Part::Texts, READ);
        };
        let h = scenario!(C32, scene: empty, steps: fall);
        let opening = crate::chrome::busy::msg::BackgroundWork::Opening;
        assert!(!h.view::<crate::chrome::busy::Busy>().has(opening));
        h.copies_agree();
    }
}
