//! C35 "Перенос и масштаб кода": Alt+Z - `TextsMsg::Wrap`, ширина переноса - у `Texts` на
//! `Fact::Frame`; размер кода - `ConfigMsg::CodeSize`. Колеса в обвязке нет до Т21в: Ctrl+колесо
//! заменяет сообщение `Config` от имени `Mouse` (трасса протокола начинается с колеса, храповик
//! К11); отрисовка кадра - старый путь (`legacy("кадр")`).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::config::msg::ConfigMsg;
    use crate::editor::texts::msg::TextsMsg;

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("кадр")
    ///   - ..
    const TRACE_1: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Texts, "Wrap")
- legacy("кадр")
  - fact(Исполнитель, "Frame")
"#;

    const TRACE_2: &str = r#"
- to(Mouse, Config, "CodeSize")
  - paint(Config, "Settings")
  - fact(Config, "Configured")
  - to(Config, Notice, "Show")
  - to(Config, Config, "Store")
    - to(Config, Disk, "WriteSettings")
      - to(Disk, Busy, "Begin")
      - spawn(Disk, "запись настроек")
"#;

    /// Показан `.txt` со строкой длиннее области, перенос выключен; файл настроек есть, запись
    /// свободна.
    fn plain(s: Scene) -> Scene {
        let line = "слово ".repeat(400);
        (s.project(&[("a.txt", line.as_str())]))
            .settings("")
            .open("a.txt")
    }

    /// Ширина переноса показанного текста.
    fn wrapped(h: &Harness) -> usize {
        let texts = h.view::<crate::editor::Texts>();

        texts.iter().next().expect("текст открыт").wrap_width()
    }

    /// Alt+Z, затем кадр: строки переносятся по ширине области.
    #[test]
    fn trace_1() {
        let steps = |h: &mut Harness| {
            h.key("Alt+Z");
            h.frame();
        };
        let h = scenario!(C35, scene: plain, steps: steps);
        h.expect_trace(TRACE_1);
        assert!(wrapped(&h) > 0);
    }

    /// Ctrl+колесо над текстом: размер кода крупнее на шаг, запись в файл настроек.
    #[test]
    fn trace_2() {
        let steps = |h: &mut Harness| {
            h.send(Part::Mouse, ConfigMsg::CodeSize { step: Some(1) });
        };
        scenario!(C35, scene: plain, steps: steps).expect_trace(TRACE_2);
    }

    /// Перенос включён у `.rs`, набор ждёт подсветки; текст закрыт - цвета отброшены.
    #[test]
    fn highlight_of_a_closed_wrapped_text_is_dropped() {
        let steps = |h: &mut Harness| {
            h.key("Alt+Z");
            h.key("B");
            let held = h.hold(Part::Parse, HIGHLIGHT);
            let path = h.path("a.rs");
            h.send(Part::Guard, TextsMsg::Drop(vec![path]));
            h.late_reply(held);
        };
        let scene = |s: Scene| s.project(&[("a.rs", "fn a() {}\n")]).open("a.rs");
        scenario!(C35, scene: scene, steps: steps);
    }

    /// `Texts` упал на переключении переноса: перенос прежний, копии согласованы.
    #[test]
    fn panic_on_wrap_keeps_the_wrap_and_copies_agree() {
        let steps = |h: &mut Harness| {
            h.panic_in(Part::Texts, Step::Msg("Wrap"));
            h.key("Alt+Z");
            h.frame();
        };
        let h = scenario!(C35, scene: plain, steps: steps);
        assert_eq!(wrapped(&h), 0);
        h.copies_agree();
    }
}
