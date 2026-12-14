//! C5 "Закрыть окно с правками, вопрос о диске": `GuardMsg::Close` -> вопрос о правках окошком
//! `Popup` (C25) -> запись (C4) -> выход: части сеанса по вопросу `Session` (C20), поток записи,
//! `WindowOp::Exit`; вопрос `Disk` о файле, изменённом
//! на диске: клавиша -> `DiskMsg::QuestionKey` -> поток перечитывания -> `Read` -> `Hold`,
//! `TextsMsg::Reload` -> `Fact::Edited` с разрывом. Кнопки окошка и вопроса - нажатие мыши
//! (`Mouse`, C27).

#[cfg(test)]
mod tests {
    use crate::app::harness::{
        Button, Harness, ModalSpot, Mods, Part, Scene, Step, Target, scenario,
    };

    type Popup = crate::chrome::popup::Popup;
    type Texts = crate::editor::Texts;
    type Disk = crate::files::disk::Disk;

    /// Поток записи текстов в трассе.
    const WRITE: &str = "запись файлов";
    /// Поток перечитывания в трассе.
    const READ: &str = "перечитать файл";

    const TRACE_1: &str = r#"
- to(Цикл, Guard, "Close")
  - to(Guard, Popup, "Ask")
- fact(Цикл, "Acted")
- to(Цикл, Mouse, "Press")
  - to(Mouse, Popup, "ModalPress")
    - to(Popup, Guard, "Answered")
      - to(Guard, Texts, "Write")
        - to(Texts, Disk, "Write")
          - to(Disk, Busy, "Begin")
          - spawn(Disk, "запись файлов")
- reply(Disk, "Stamp")
- reply(Disk, "Written")
  - to(Disk, Busy, "End")
  - to(Disk, Texts, "Saved")
    - fact(Texts, "Saved")
      - spawn(Session, "восстановление")
  - to(Disk, Guard, "Written")
    - to(Guard, Session, "Exit")
      - to(Session, Texts, "Keep")
        - to(Texts, Session, "Answered")
      - to(Session, Panes, "Keep")
        - to(Panes, Session, "Answered")
      - to(Session, Files, "Keep")
        - to(Files, Session, "Answered")
      - to(Session, Layout, "Keep")
        - to(Layout, Session, "Answered")
          - spawn(Session, "запись сеанса")
          - window(Session, "Exit")
"#;

    const TRACE_2: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Mouse, "Press")
  - to(Mouse, Disk, "Answer")
    - spawn(Disk, "перечитать файл")
- reply(Disk, "Read")
  - to(Disk, Texts, "Hold")
  - to(Disk, Texts, "Reload")
    - fact(Texts, "Edited")
"#;

    /// Один `.txt` с правками; проект открыт; без git и проверок.
    fn edited(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")])
            .open("a.txt")
            .edited("a.txt", "аа")
    }

    /// Показанный `.txt` без правок изменён на диске, вопрос о нём задан; без серверов, git,
    /// строки поиска.
    fn changed(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")])
            .open("a.txt")
            .changed("a.txt", "б")
    }

    /// Закрыть окно, в окошке нажата "сохранить", запись удалась.
    fn close_and_save(h: &mut Harness) {
        h.close_window();
        click(h, 2);
        h.run(Part::Disk, WRITE);
    }

    /// Нажата "взять с диска" (основная кнопка вопроса).
    fn take(h: &mut Harness) {
        click(h, 1);
        h.run(Part::Disk, READ);
    }

    /// Нажатие кнопки `button` окошка или вопроса о файле.
    fn click(h: &mut Harness, button: usize) {
        let at = h.spot(Target::Modal(ModalSpot::Button(button)));
        h.press(at, Button::Left, Mods::NONE);
    }

    /// Перечитывание идёт, вкладку закрыли: ответ потока без текста отброшен.
    fn closed_while_reading(h: &mut Harness) {
        h.key("Enter");
        let read = h.hold(Part::Disk, READ);
        h.key("Ctrl+W");
        h.late_reply(read);
    }

    fn fall_on_question(h: &mut Harness) {
        h.panic_in(Part::Disk, Step::Msg("QuestionKey"));
        h.key("Enter");
    }

    fn fall_on_close(h: &mut Harness) {
        h.panic_in(Part::Guard, Step::Msg("Close"));
        h.close_window();
    }

    #[test]
    fn trace_1() {
        let h = scenario!(C5, scene: edited, steps: close_and_save);
        h.expect_trace(TRACE_1);
        assert!(h.ended());
    }

    #[test]
    fn trace_2() {
        let h = scenario!(C5, scene: changed, steps: take);
        h.expect_trace(TRACE_2);
        let text = h
            .view::<Texts>()
            .iter()
            .next()
            .map(|e| e.buffer().snapshot().text());
        assert_eq!(text.as_deref(), Some("б"));
        assert!(h.view::<Disk>().question().is_none());
        h.copies_agree();
    }

    #[test]
    fn close_without_edits_exits_at_once() {
        let close = |h: &mut Harness| h.close_window();
        let h = scenario!(C5, scene: |s: Scene| s.project(&[("a.txt", "а")]).open("a.txt"), steps: close);
        assert!(h.ended());
    }

    /// Закрыть окно во время записи: окно ждёт её, потом правок нет - выход.
    #[test]
    fn close_during_a_save_exits_after_it() {
        let steps = |h: &mut Harness| {
            h.key("Ctrl+S");
            h.close_window();
            assert!(h.view::<Popup>().modal().is_none());
            h.run(Part::Disk, WRITE);
        };
        assert!(scenario!(C5, scene: edited, steps: steps).ended());
    }

    #[test]
    fn read_after_the_tab_closed_is_dropped() {
        scenario!(C5, scene: changed, steps: closed_while_reading);
    }

    /// `Disk` упал на клавише вопроса: вопрос остаётся, текст под ним правится (`Hold` снят).
    #[test]
    fn reset_after_panic_on_question_key_keeps_the_question() {
        let h = scenario!(C5, scene: changed, steps: fall_on_question);
        assert!(h.view::<Disk>().question().is_some());
        h.copies_agree();
    }

    /// `Guard` упал на закрытии: окно не закрылось, правки - в аварийное сохранение каталога
    /// состояния прогона, повторное закрытие спрашивает снова.
    #[test]
    fn reset_after_panic_on_close_keeps_the_window_and_asks_again() {
        let mut h = scenario!(C5, scene: edited, steps: fall_on_close);
        assert!(!h.ended() && h.view::<Popup>().modal().is_none());
        let rescued = std::fs::read_dir(h.state("recovery")).expect("аварийное сохранение");
        assert_eq!(rescued.count(), 1);
        h.close_window();
        assert!(h.view::<Popup>().modal().is_some());
        h.copies_agree();
    }
}
