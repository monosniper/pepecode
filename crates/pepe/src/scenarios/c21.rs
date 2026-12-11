//! C21 "Настройки": значение -> `ConfigMsg::Store` -> запись настроек очередью `Disk` ->
//! применение, `Fact::Configured`; записанная вкладка файла настроек - `Fact::Saved` ->
//! применение. Клавиши экрана настроек - старый путь строк `Keymap` (`legacy("клавиша")`, Т15в),
//! открытый экран закрывает основную область (`PanesMsg::Cover` -> `Fact::Shown { covered }`);
//! получатели новых настроек - мост Т15б, открытая вкладка файла сверяется `Disk`. Колесо
//! обвязке недоступно до Т21а: колонку раздела листает PageDown.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, SETTINGS, Scene, Step, scenario};

    /// Поток записи файла настроек (очередь `Disk`) в трассе.
    const WRITE: &str = "запись настроек";
    /// Поток записи вкладок (очередь `Disk`) в трассе.
    const SAVE: &str = "запись файлов";
    /// Поток чтения файла настроек после сброса.
    const READ: &str = "чтение настроек";
    /// Поток отчёта о подключениях.
    const CONNECT: &str = "подключения";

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
    /// - legacy("применить настройки")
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
      - to(Config, Disk, "WriteSettings")
        - to(Disk, Busy, "Begin")
        - spawn(Disk, "запись настроек")
- reply(Disk, "SettingsDone")
  - to(Disk, Busy, "End")
  - to(Disk, Config, "Answered")
    - paint(Config, "Settings")
    - fact(Config, "Configured")
    - legacy("применить настройки")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("применить настройки")
    const TRACE_3: &str = r#"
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
      - paint(Config, "Settings")
      - fact(Config, "Configured")
      - legacy("применить настройки")
  - to(Disk, Guard, "Written")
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
    - to(Setup, Busy, "Begin")
    - spawn(Setup, "подключения")
- reply(Setup, "Connections")
  - to(Setup, Busy, "End")
"#;

    /// Файл настроек есть, вкладок нет, экран закрыт.
    fn scene(s: Scene) -> Scene {
        s.settings("theme = forest\n")
    }

    /// Проект открыт, вкладка файла настроек правлена: сменилась только тема.
    fn edited(s: Scene) -> Scene {
        scene(s)
            .project(&[("a.txt", "а")])
            .open(SETTINGS)
            .edited(SETTINGS, "theme = midnight\n")
    }

    fn page(h: &mut Harness) {
        h.key("Ctrl+Comma");
        h.key("PageDown");
    }

    /// Экран открыт на первой строке - теме; вправо - следующая тема.
    fn theme(h: &mut Harness) {
        h.key("Ctrl+Comma");
        h.key("Right");
        h.run(Part::Disk, WRITE);
    }

    fn save(h: &mut Harness) {
        h.key("Ctrl+S");
        h.run(Part::Disk, SAVE);
    }

    /// Отчёт без сети и программ: поток отвечает отказом - тем же `Connections`, пустым.
    fn connections(h: &mut Harness) {
        h.key("Ctrl+Shift+Comma");
        h.lose(Part::Setup, CONNECT);
    }

    /// Чтение файла после сброса обогнала запись новой темы: его ответ устарел.
    fn reread(h: &mut Harness) {
        h.panic_in(Part::Config, Step::Msg("Store"));
        h.key("Ctrl+Comma");
        h.key("Right");
        let read = h.hold(Part::Config, READ);
        h.key("Right");
        h.run(Part::Disk, WRITE);
        h.late_reply(read);
    }

    fn fall(h: &mut Harness) {
        h.panic_in(Part::Config, Step::Msg("Answered"));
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
        let h = scenario!(C21, scene: edited, steps: save);
        h.expect_trace(TRACE_3);
        let theme = &h.view::<crate::config::Config>().settings().theme_name;
        assert_eq!(theme, "midnight");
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
