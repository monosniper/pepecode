//! C1 "Открыть файл": `TextsMsg::Open` не открытого файла -> поток чтения -> `Loaded` ->
//! `DiskMsg::Stamp`, `Fact::Opened` (место прошлого закрытия - `TextsMsg::Place` от `Session`) ->
//! `PanesMsg::Put` -> `Fact::Shown` (C2). Получатели `Opened` из поздних задач - мосты `Texts`
//! (git Т13, замечания Т10, грамматика Т7б, сервер Т7а, предпросмотр поиска Т11в, чат
//! стенограммы Т12б), получатели `Shown` - мосты C2; вкладки прошлого сеанса `Panes` ставит
//! сам по `Put`.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::texts::msg::{How, Placement, TextsMsg};

    /// Поток чтения файла в трассе.
    const READ: &str = "открытие файла";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("экран настроек")
    /// - legacy("поиск в файле")
    /// - legacy("указатель")
    /// - legacy("авторы строк")
    /// - legacy("предпросмотр")
    /// - legacy("авторы и изменения")
    /// - legacy("замечания")
    /// - legacy("грамматика")
    /// - legacy("сервер языка")
    /// - legacy("предпросмотр поиска")
    /// - legacy("чат стенограммы")
    const TRACE: &str = r#"
- to(Files, Texts, "Open")
  - to(Texts, History, "Left")
  - to(Texts, Panes, "Focus")
  - to(Texts, Busy, "Begin")
  - spawn(Texts, "открытие файла")
- reply(Texts, "Loaded")
  - to(Texts, Busy, "End")
  - to(Texts, Disk, "Stamp")
  - fact(Texts, "Opened")
    - to(Session, Texts, "Place")
  - to(Texts, Panes, "Put")
    - to(Panes, History, "Left")
    - legacy("экран настроек")
    - fact(Panes, "Shown")
      - fact(Texts, "Caret")
    - legacy("поиск в файле")
    - legacy("указатель")
    - legacy("авторы строк")
      - to(Цикл, Vcs, "Blame")
        - spawn(Vcs, "авторы строк")
    - legacy("предпросмотр")
  - legacy("авторы и изменения")
    - to(Цикл, Vcs, "Blame")
      - spawn(Vcs, "авторы строк")
    - to(Цикл, Vcs, "Diff")
  - legacy("замечания")
  - legacy("грамматика")
  - legacy("сервер языка")
  - legacy("предпросмотр поиска")
  - legacy("чат стенограммы")
    - to(Цикл, Talk, "ScriptShown")
"#;

    /// Место прошлого закрытия `b.txt`: курсор во второй строке.
    fn placement() -> Placement {
        let at = |line| pepe_core::Cursor { line, column: 0 };
        Placement {
            carets: vec![(at(1), at(1))],
            top: (at(0), 0.0),
            left: 0.0,
            folds: Vec::new(),
        }
    }

    /// `.txt` без git и серверов: показан `a.txt`, `b.txt` не открыт, у него есть место прошлого
    /// закрытия.
    fn scene(s: Scene) -> Scene {
        s.project(&[("a.txt", "а"), ("b.txt", "б\nв\n")])
            .open("a.txt")
            .placement("b.txt", placement())
    }

    fn open(h: &mut Harness, how: How) {
        let path = h.path("b.txt");
        h.send(
            Part::Files,
            TextsMsg::Open {
                path,
                at: None,
                how,
            },
        );
    }

    fn read(h: &mut Harness) {
        open(h, How::default());
        h.run(Part::Texts, READ);
    }

    /// Предпросмотр поиска открывает `b.txt` и уходит с него, пока файл читается.
    fn left(h: &mut Harness) {
        let how = How {
            peek: true,
            ..How::quiet()
        };
        open(h, how);
        let held = h.hold(Part::Texts, READ);
        let under = h.path("b.txt");
        h.send(Part::Search, TextsMsg::DropClean { under });
        h.late_reply(held);
    }

    fn fall(h: &mut Harness) {
        h.panic_in(Part::Texts, Step::Msg("Loaded"));
        read(h);
    }

    #[test]
    fn trace() {
        scenario!(C1, scene: scene, steps: read).expect_trace(TRACE);
    }

    #[test]
    fn reply_after_the_peek_left_is_dropped() {
        scenario!(C1, scene: scene, steps: left);
    }

    #[test]
    fn panic_on_loaded_resets_texts_and_copies_agree() {
        scenario!(C1, scene: scene, steps: fall).copies_agree();
    }

    /// Текст открыт, а `Panes` упал на его вкладке: вкладку даёт повтор `Resynced`.
    #[test]
    fn panic_on_put_leaves_no_text_without_a_tab() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Panes, Step::Msg("Put"));
            read(h);
        };
        scenario!(C1, scene: scene, steps: fall).copies_agree();
    }

    #[test]
    fn fallen_reading_thread_fails_the_opening() {
        let lose = |h: &mut Harness| {
            open(h, How::default());
            h.lose(Part::Texts, READ);
        };
        let h = scenario!(C1, scene: scene, steps: lose);
        assert_eq!(h.view::<crate::editor::Texts>().iter().count(), 1);
    }
}
