//! C3 "Закрыть вкладку": `PanesMsg::Close` -> `TextsMsg::Close` -> `Fact::Closed`; правки -
//! вопрос `Guard`. Клавиши - старый путь (`legacy("клавиша")`), показ соседней вкладки -
//! `Fact::Shown` (C2) с мостами его получателей. Окошки - пока `Chrome` (`Popup` протокола -
//! Т24б).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    /// Поток чтения каталога в трассе.
    const LIST: &str = "чтение каталога";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - fact(Цикл, "Acted")
    ///   - to(Цикл, Keymap, "Key")
    ///     - ..
    /// - legacy("поиск в файле")
    /// - legacy("указатель")
    /// - legacy("авторы строк")
    /// - legacy("предпросмотр")
    const TRACE_1: &str = r#"
- legacy("клавиша")
  - to(Цикл, Panes, "Close")
    - to(Panes, Texts, "Close")
      - fact(Texts, "Closed")
        - fact(Panes, "Shown")
          - fact(Texts, "Caret")
        - legacy("поиск в файле")
        - legacy("указатель")
        - legacy("авторы строк")
        - legacy("предпросмотр")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - fact(Цикл, "Acted")
    ///   - to(Цикл, Keymap, "Key")
    ///     - ..
    /// - legacy("клавиша")
    ///   - fact(Цикл, "Acted")
    /// - legacy("клавиша")
    ///   - to(Цикл, Mouse, "Press")
    ///     - to(Mouse, Popup, "ModalPress")
    ///       - ..
    /// - legacy("поиск в файле")
    /// - legacy("указатель")
    /// - legacy("авторы строк")
    /// - legacy("предпросмотр")
    const TRACE_2: &str = r#"
- legacy("клавиша")
  - to(Цикл, Panes, "Close")
    - to(Panes, Texts, "Close")
      - to(Texts, Guard, "Unsaved")
        - to(Guard, Chrome, "Ask")
- legacy("клавиша")
- legacy("клавиша")
  - to(Chrome, Guard, "Answered")
    - to(Guard, Texts, "Drop")
      - fact(Texts, "Closed")
        - fact(Panes, "Shown")
          - fact(Texts, "Caret")
        - legacy("поиск в файле")
        - legacy("указатель")
        - legacy("авторы строк")
        - legacy("предпросмотр")
"#;

    /// Две вкладки в одной панели, показана `b.txt`; без серверов, git, чатов.
    fn scene(s: Scene) -> Scene {
        s.project(&[("src/a.txt", "а"), ("b.txt", "б")])
            .open("src/a.txt")
            .open("b.txt")
    }

    /// То же, `b.txt` с правками.
    fn edited(s: Scene) -> Scene {
        scene(s).edited("b.txt", "бб")
    }

    fn close(h: &mut Harness) {
        h.key("Ctrl+W");
    }

    /// Окошко о правках: фокус с "сохранить" - на "не сохранять", нажата.
    fn discard(h: &mut Harness) {
        h.key("Ctrl+W");
        h.key("Right");
        h.key("Enter");
    }

    /// Вкладка закрыта, пока каталог читался; каталог свёрнут и раскрыт заново: первое чтение
    /// устарело.
    fn reread(h: &mut Harness) {
        h.key("Ctrl+W");
        h.key("Alt+1");
        h.key("Down");
        h.key("Right");
        let first = h.hold(Part::Files, LIST);
        h.key("Left");
        h.key("Right");
        h.run(Part::Files, LIST);
        h.late_reply(first);
    }

    fn fall(h: &mut Harness) {
        h.panic_in(Part::Texts, Step::Msg("Close"));
        h.key("Ctrl+W");
    }

    #[test]
    fn trace_1() {
        scenario!(C3, scene: scene, steps: close).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        scenario!(C3, scene: edited, steps: discard).expect_trace(TRACE_2);
    }

    #[test]
    fn reply_after_closing_and_refolding_is_dropped() {
        scenario!(C3, scene: scene, steps: reread);
    }

    #[test]
    fn panic_on_close_resets_texts_and_copies_agree() {
        scenario!(C3, scene: scene, steps: fall).copies_agree();
    }
}
