//! C21 "Настройки": значение -> `ConfigMsg::Store` -> свой поток записи `Config` -> применение,
//! `Fact::Configured`. Клавиши экрана настроек - старый путь строк `Keymap` (`legacy("клавиша")`,
//! Т15в, Т4а), открытый экран закрывает основную область (`PanesMsg::Cover` ->
//! `Fact::Shown { covered }`); проверка записи вкладок перед записью настроек и запись вкладок
//! после неё - мосты Т4а, получатели новых настроек - мост Т15б, сверка открытой вкладки файла -
//! мост Т5. Колесо обвязке недоступно до Т21а: колонку раздела листает PageDown; запись вкладок
//! старым путём в обвязке не идёт.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    /// Поток записи файла настроек в трассе.
    const WRITE: &str = "запись настроек";
    /// Поток чтения файла настроек после сброса.
    const READ: &str = "чтение настроек";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    /// - legacy("клавиша")
    const TRACE_1: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Panes, "Cover")
      - fact(Panes, "Shown")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    /// - legacy("клавиша")
    ///   - to(Keymap, Setup, "Key")
    ///     - ..
    /// - legacy("запись вкладок")
    ///   - to(Config, Disk, "WriteSettings")
    ///     - to(Disk, Busy, "Begin")
    ///     - spawn(Disk, "запись настроек")
    /// - legacy("применить настройки")
    /// - legacy("сверка вкладки настроек")
    /// - legacy("вкладки после настроек")
    const TRACE_2: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Panes, "Cover")
      - fact(Panes, "Shown")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Config, "Store")
      - legacy("запись вкладок")
        - to(Цикл, Config, "Write")
          - to(Config, Busy, "Begin")
          - spawn(Config, "запись настроек")
- reply(Config, "Written")
  - to(Config, Busy, "End")
  - paint(Config, "Settings")
  - fact(Config, "Configured")
  - legacy("применить настройки")
  - legacy("сверка вкладки настроек")
  - legacy("вкладки после настроек")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - to(Keymap, Guard, "Save")
    ///     - to(Guard, Texts, "Write")
    ///       - to(Texts, Disk, "Write")
    ///         - to(Disk, Busy, "Begin")
    ///         - spawn(Disk, "запись файлов")
    ///   - reply(Disk, "Stamp")
    ///   - reply(Disk, "Written")
    ///     - to(Disk, Busy, "End")
    ///     - to(Disk, Texts, "Saved")
    ///       - fact(Texts, "Saved")
    ///         - spawn(Session, "восстановление")
    ///         - paint(Config, "Settings")
    ///         - fact(Config, "Configured")
    ///     - to(Disk, Guard, "Written")
    const TRACE_3: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Busy, "Start")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - to(Keymap, Setup, "Toggle")
    ///     - ..
    const TRACE_4: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Panes, "Cover")
      - fact(Panes, "Shown")
    - to(Цикл, Busy, "Start")
"#;

    /// Файл настроек есть, вкладок нет, экран закрыт.
    fn scene(s: Scene) -> Scene {
        s.settings("theme = forest\n")
    }

    /// Проект с правленой вкладкой; файл настроек есть.
    fn edited(s: Scene) -> Scene {
        scene(s)
            .project(&[("a.txt", "а")])
            .open("a.txt")
            .edited("a.txt", "аа")
    }

    fn page(h: &mut Harness) {
        h.key("Ctrl+Comma");
        h.key("PageDown");
    }

    /// Экран открыт на первой строке - теме; вправо - следующая тема.
    fn theme(h: &mut Harness) {
        h.key("Ctrl+Comma");
        h.key("Right");
        h.run(Part::Config, WRITE);
    }

    fn save(h: &mut Harness) {
        h.key("Ctrl+S");
    }

    fn connections(h: &mut Harness) {
        h.key("Ctrl+Shift+Comma");
    }

    /// Чтение файла после сброса обогнала запись новой темы: его ответ устарел.
    fn reread(h: &mut Harness) {
        h.panic_in(Part::Config, Step::Msg("Store"));
        h.key("Ctrl+Comma");
        h.key("Right");
        let read = h.hold(Part::Config, READ);
        h.key("Right");
        h.run(Part::Config, WRITE);
        h.late_reply(read);
    }

    fn fall(h: &mut Harness) {
        h.panic_in(Part::Config, Step::Msg("Written"));
        theme(h);
    }

    #[test]
    fn trace_1() {
        scenario!(C21, scene: scene, steps: page).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        scenario!(C21, scene: scene, steps: theme).expect_trace(TRACE_2);
    }

    #[test]
    fn trace_3() {
        scenario!(C21, scene: edited, steps: save).expect_trace(TRACE_3);
    }

    #[test]
    fn trace_4() {
        scenario!(C21, scene: scene, steps: connections).expect_trace(TRACE_4);
    }

    #[test]
    fn reread_overtaken_by_a_write_is_dropped() {
        scenario!(C21, scene: scene, steps: reread);
    }

    #[test]
    fn panic_on_written_keeps_the_settings_and_copies_agree() {
        scenario!(C21, scene: scene, steps: fall).copies_agree();
    }
}
