//! C6 "Перемены на диске": слежка -> `DiskMsg::Changes` -> `Fact::DiskChanged` всем (`Vcs`, `Diag`,
//! `Search`, `Files`, `Viewers` слушают сами; серверы и иерархия типов - мосты Т7а, Т8), затем
//! сверка открытых текстов потоком `Disk` -> `Checked` -> вопрос (`TextsMsg::Hold`) или новый
//! текст. Фокус окна и смена ветки - полная сверка. Устаревшее - итог сверки закрытого текста;
//! паника - `Disk` на `Changes`: полная сверка по сроку.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    /// Поток сверки с диском в трассе.
    const CHECK: &str = "сверка с диском";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("ответы серверов устарели")
    /// - legacy("иерархия типов")
    const TRACE: &str = r#"
- reply(Disk, "Changes")
  - fact(Disk, "DiskChanged")
  - legacy("ответы серверов устарели")
  - legacy("иерархия типов")
  - spawn(Disk, "сверка с диском")
- reply(Disk, "Checked")
  - to(Disk, Texts, "Hold")
"#;

    /// Открытый `.txt` с несохранёнными правками; без git, серверов и проверок.
    fn edited(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")])
            .open("a.txt")
            .edited("a.txt", "аа")
    }

    /// Открытый `.txt` без правок.
    fn clean(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")]).open("a.txt")
    }

    /// Открытая картинка (байты не картинки: вид - ошибка чтения).
    fn picture(s: Scene) -> Scene {
        s.project(&[("a.png", "не картинка")]).open("a.png")
    }

    fn foreign(h: &mut Harness) {
        std::fs::write(h.path("a.txt"), "чужое").expect("файл");
        h.disk(&[("a.txt", false)], false);
        h.run(Part::Disk, CHECK);
    }

    #[test]
    fn trace() {
        let h = scenario!(C6, scene: edited, steps: foreign);
        h.expect_trace(TRACE);
        assert!(h.view::<crate::files::disk::Disk>().question().is_some());
    }

    /// Без правок изменённый файл перечитан молча: вопроса нет, текст - с диска.
    #[test]
    fn clean_text_is_reloaded() {
        let h = scenario!(C6, scene: clean, steps: foreign);
        assert!(h.view::<crate::files::disk::Disk>().question().is_none());
        let texts = h.view::<crate::editor::Texts>();
        let text = texts
            .get(&h.path("a.txt"))
            .expect("текст")
            .buffer()
            .snapshot()
            .text();
        assert_eq!(text, "чужое");
        h.copies_agree();
    }

    /// Итог сверки пришёл, когда текст уже закрыт: отброшен.
    #[test]
    fn check_of_a_closed_text_is_dropped() {
        let late = |h: &mut Harness| {
            std::fs::write(h.path("a.txt"), "чужое").expect("файл");
            h.disk(&[("a.txt", false)], false);
            let held = h.hold(Part::Disk, CHECK);
            h.key("Ctrl+W");
            h.late_reply(held);
        };
        scenario!(C6, scene: clean, steps: late);
    }

    /// `Disk` упал на пачке перемен: перемены потеряны - по сроку полная сверка, вопрос задан.
    #[test]
    fn reset_after_panic_on_changes_checks_everything_on_the_deadline() {
        let fall = |h: &mut Harness| {
            std::fs::write(h.path("a.txt"), "чужое").expect("файл");
            h.panic_in(Part::Disk, Step::Msg("Changes"));
            h.disk(&[("a.txt", false)], false);
            h.advance(std::time::Duration::ZERO);
            h.run(Part::Disk, CHECK);
        };
        let h = scenario!(C6, scene: edited, steps: fall);
        assert!(h.view::<crate::files::disk::Disk>().question().is_some());
        h.copies_agree();
    }

    /// Файл вида изменился: `Viewers` читает вид заново по факту.
    #[test]
    fn changed_picture_is_read_again() {
        let changed = |h: &mut Harness| h.disk(&[("a.png", false)], false);
        let h = scenario!(C6, scene: picture, steps: changed);
        assert!(h.jobs().iter().any(|job| job.name == "чтение картинки"));
    }

    /// Окно получило фокус: открытые тексты сверяются с диском, дерево перечитывается.
    #[test]
    fn focus_checks_open_texts_and_rereads_the_tree() {
        let h = scenario!(C6, scene: clean, steps: |h: &mut Harness| h.focus());
        let jobs = h.jobs();
        assert!(jobs.iter().any(|job| job.name == CHECK));
        assert!(jobs.iter().any(|job| job.name == "чтение каталогов"));
    }
}
