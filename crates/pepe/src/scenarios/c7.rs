//! C7 "Действия с файлами": клавиша дерева -> `FilesMsg::Step` -> `FileOpsMsg::AskRename` ->
//! строка имени у `Prompt` по вопросу; Enter - ответ `Typed` -> поток проверки места -> поток
//! переноса -> дерево перечитывает каталоги и выбирает новый путь, строка закрыта. Клавиши
//! строки - старый путь `Prompt` (`legacy("клавиша")`, Т12а); открытое за путём - мост
//! `legacy("перенос")` к `follow_move` (Т6б, `Fact::Moved`).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    /// Потоки в трассе.
    const CHECK: &str = "проверка мест";
    const TRANSFER: &str = "перенос";
    const LIST: &str = "чтение каталогов";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - to(Keymap, Prompt, "Key")
    ///     - ..
    /// - legacy("перенос")
    ///   - fact(FileOps, "Moved")
    const TRACE: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Files, "Step")
    - to(Files, FileOps, "AskRename")
      - to(FileOps, Prompt, "Ask")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Prompt, FileOps, "Answered")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Prompt, FileOps, "Answered")
      - spawn(FileOps, "проверка мест")
- reply(FileOps, "Done")
  - to(FileOps, Busy, "Begin")
  - spawn(FileOps, "перенос")
- reply(FileOps, "Done")
  - to(FileOps, Busy, "End")
  - legacy("перенос")
  - to(FileOps, Files, "Reread")
    - spawn(Files, "чтение каталогов")
  - to(FileOps, Files, "Reread")
    - spawn(Files, "чтение каталогов")
  - to(FileOps, Files, "Choose")
  - to(FileOps, Prompt, "Close")
- reply(Files, "Listed")
- reply(Files, "Listed")
"#;

    /// Файл не открыт, выбран в дереве, клавиши у дерева; без git и серверов, корень показан.
    fn tree(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")]).tree("a.txt")
    }

    /// Shift+F6: поле нового имени с выделенным `a`; `b` вместо него, Enter.
    fn typed(h: &mut Harness) {
        h.key("Shift+F6");
        h.key("B");
        h.key("Enter");
    }

    fn renamed(h: &mut Harness) {
        typed(h);
        h.run(Part::FileOps, CHECK);
        h.run(Part::FileOps, TRANSFER);
        h.run(Part::Files, LIST);
        h.run(Part::Files, LIST);
    }

    #[test]
    fn trace() {
        let h = scenario!(C7, scene: tree, steps: renamed);
        h.expect_trace(TRACE);
        assert!(h.path("b.txt").exists() && !h.path("a.txt").exists());
        let moving = crate::chrome::busy::msg::BackgroundWork::Moving;
        assert!(!h.view::<crate::chrome::busy::Busy>().has(moving));
        assert!(h.view::<crate::search::prompt::Prompt>().line().is_none());
    }

    /// Каталог перечитан дважды: ответ первого чтения после второго - устаревший, отброшен.
    #[test]
    fn first_listing_after_the_second_is_dropped() {
        let late = |h: &mut Harness| {
            typed(h);
            h.run(Part::FileOps, CHECK);
            h.run(Part::FileOps, TRANSFER);
            let held = h.hold(Part::Files, LIST);
            h.run(Part::Files, LIST);
            h.late_reply(held);
        };
        scenario!(C7, scene: tree, steps: late);
    }

    /// `FileOps` упал на Enter в строке имени: строка закрыта без ответа, ничего не начато.
    #[test]
    fn panic_on_the_typed_name_closes_the_line_and_starts_nothing() {
        let fall = |h: &mut Harness| {
            h.key("Shift+F6");
            h.panic_in(Part::FileOps, Step::Msg("Answered"));
            h.key("Enter");
        };
        let h = scenario!(C7, scene: tree, steps: fall);
        assert!(h.view::<crate::search::prompt::Prompt>().line().is_none());
        assert!(h.jobs().is_empty());
        h.copies_agree();
    }
}
