//! C2 "Показ вкладки": `PanesMsg::Switch` или `TextsMsg::Open` открытого файла ->
//! `PanesMsg::Put` -> `Fact::Shown` -> `Fact::Caret`. Смена вкладки клавишей - старый путь строки
//! `Keymap` (`legacy("клавиша")`, Т17б); место ухода - из копии `Caret` у `Panes`, экран
//! настроек - мост Т15в, получатели `Shown` - мосты Т11а, Т21в, Т13, Т16в.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::texts::msg::{How, TextsMsg};

    /// Поток чтения каталога в трассе.
    const LIST: &str = "чтение каталога";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - ..
    /// - legacy("экран настроек")
    /// - legacy("поиск в файле")
    /// - legacy("указатель")
    /// - legacy("авторы строк")
    /// - legacy("предпросмотр")
    const TRACE_1: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Panes, "Switch")
      - to(Panes, History, "Left")
      - legacy("экран настроек")
      - fact(Panes, "Shown")
        - fact(Texts, "Caret")
      - legacy("поиск в файле")
      - legacy("указатель")
      - legacy("авторы строк")
      - legacy("предпросмотр")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("экран настроек")
    /// - legacy("поиск в файле")
    /// - legacy("указатель")
    /// - legacy("авторы строк")
    /// - legacy("предпросмотр")
    const TRACE_2: &str = r#"
- to(Files, Texts, "Open")
  - to(Texts, History, "Left")
  - to(Texts, Panes, "Focus")
  - to(Texts, Panes, "Put")
    - legacy("экран настроек")
    - fact(Panes, "Shown")
      - fact(Texts, "Caret")
    - legacy("поиск в файле")
    - legacy("указатель")
    - legacy("авторы строк")
    - legacy("предпросмотр")
"#;

    /// Две вкладки `.txt` в одной панели, показана `b.txt`; без git, серверов, предпросмотра,
    /// строк ввода и экрана настроек.
    fn scene(s: Scene) -> Scene {
        s.project(&[("src/a.txt", "а"), ("b.txt", "б")])
            .open("src/a.txt")
            .open("b.txt")
    }

    fn cycle(h: &mut Harness) {
        h.key("Ctrl+Tab");
    }

    /// Щелчок в дереве по открытому `src/a.txt`.
    fn pick(h: &mut Harness) {
        let how = How {
            aside: false,
            record: true,
            skip_history: false,
            peek: false,
            template: None,
        };
        let path = h.path("src/a.txt");
        h.send(
            Part::Files,
            TextsMsg::Open {
                path,
                at: None,
                how,
            },
        );
    }

    /// Вкладка сменилась, пока каталог читался; каталог свёрнут и раскрыт заново: первое чтение
    /// устарело.
    fn reread(h: &mut Harness) {
        h.key("Alt+1");
        h.key("Down");
        h.key("Right");
        let first = h.hold(Part::Files, LIST);
        h.key("Ctrl+Tab");
        h.key("Alt+1");
        h.key("Left");
        h.key("Right");
        h.run(Part::Files, LIST);
        h.late_reply(first);
    }

    fn fall(h: &mut Harness) {
        h.panic_in(Part::Panes, Step::Msg("Switch"));
        h.key("Ctrl+Tab");
    }

    #[test]
    fn trace_1() {
        scenario!(C2, scene: scene, steps: cycle).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        scenario!(C2, scene: scene, steps: pick).expect_trace(TRACE_2);
    }

    #[test]
    fn reply_after_switching_and_refolding_is_dropped() {
        scenario!(C2, scene: scene, steps: reread);
    }

    #[test]
    fn panic_on_switch_resets_panes_and_copies_agree() {
        scenario!(C2, scene: scene, steps: fall).copies_agree();
    }
}
