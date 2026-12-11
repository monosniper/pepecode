//! C4 "Сохранить": Ctrl+S -> `GuardMsg::Save` -> `TextsMsg::Write` -> очередь записей `Disk`,
//! поток записи -> `Stamp`, `Written` -> `TextsMsg::Saved` (`Fact::Saved`), `GuardMsg::Written`.
//! Устаревшее - ответ записи после сброса `Disk`; паника - `Disk` на `Written`.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::files::disk::msg::DiskMsg;

    /// Поток записи текстов в трассе.
    const WRITE: &str = "запись файлов";

    const TRACE: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Guard, "Save")
    - to(Guard, Notice, "Clear")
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
"#;

    /// Один `.txt` с правками, не файл настроек; проект открыт; без git, проверок, ждущих
    /// закрытия.
    fn scene(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")])
            .open("a.txt")
            .edited("a.txt", "аа")
    }

    fn save(h: &mut Harness) {
        h.key("Ctrl+S");
        h.run(Part::Disk, WRITE);
    }

    /// Правка той же длины: отметка записанного файла (время сводка скрывает) сводку не меняет -
    /// проверяется итог записи.
    fn same_size(s: Scene) -> Scene {
        s.project(&[("a.txt", "аб")])
            .open("a.txt")
            .edited("a.txt", "ба")
    }

    /// Запись идёт, `Disk` сброшен (паника на щелчке по кодировке): итог записи пришёл без
    /// задания - отброшен.
    fn late(h: &mut Harness) {
        h.key("Ctrl+S");
        let written = h.hold(Part::Disk, WRITE);
        h.panic_in(Part::Disk, Step::Msg("EncodingMenu"));
        h.send(Part::Mouse, DiskMsg::EncodingMenu);
        h.late_reply(written);
    }

    fn fall(h: &mut Harness) {
        h.panic_in(Part::Disk, Step::Msg("Written"));
        save(h);
    }

    #[test]
    fn trace() {
        scenario!(C4, scene: scene, steps: save).expect_trace(TRACE);
    }

    #[test]
    fn written_after_the_reset_of_the_disk_is_dropped() {
        scenario!(C4, scene: same_size, steps: late);
    }

    /// `Disk` упал на ответе записи: знак записи погас, `Guard` не ждёт записи, тексты остались
    /// с правками - их запишет следующая Ctrl+S.
    #[test]
    fn reset_after_panic_on_written_keeps_the_edits_and_ends_the_save() {
        let mut h = scenario!(C4, scene: scene, steps: fall);
        h.copies_agree();
        save(&mut h);
        h.copies_agree();
    }
}
