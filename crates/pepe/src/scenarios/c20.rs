//! C20 "Сеанс и восстановление": запись по сроку после действий - вопрос `Keep` каждому
//! владельцу части (`Texts`, `Panes`, `Files`, `Layout`), ответ `PartAnswer::Part`, текст
//! собирает `Session` и отдаёт потоку записи; запуск с каталогом проекта - поток чтения
//! сеанса, `Read` -> `FilesMsg::Resume`, `TextsMsg::Resume` -> раскладка `Panes` и открытие
//! вкладок; найденное после сбоя - окошко `Popup`, "восстановить" - `TextsMsg::Rescued`.
//! Нажатия мыши в обвязке нет до Т21а: кнопку окошка выбирает клавиша.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Source, Step, scenario};
    use crate::files::msg::FilesMsg;

    /// Поток записи окна и сеанса в трассе.
    const WRITE: &str = "запись сеанса";
    /// Поток чтения сеанса в трассе.
    const READ: &str = "чтение сеанса";
    /// Поток поиска сохранённого после сбоя в трассе.
    const RESCUE: &str = "поиск спасённого";

    const TRACE_1: &str = r#"
- deadline(Session, "запись сеанса")
  - to(Session, Texts, "Keep")
    - to(Texts, Session, "Answered")
  - to(Session, Panes, "Keep")
    - to(Panes, Session, "Answered")
  - to(Session, Files, "Keep")
    - to(Files, Session, "Answered")
  - to(Session, Layout, "Keep")
    - to(Layout, Session, "Answered")
      - spawn(Session, "запись сеанса")
"#;

    const TRACE_2: &str = r#"
- to(Цикл, Files, "OpenProject")
  - to(Files, Layout, "ShowPanel")
    - fact(Layout, "Laid")
  - to(Files, Files, "List")
    - to(Files, Busy, "Begin")
    - spawn(Files, "чтение каталога")
  - window(Files, "Title")
  - fact(Files, "ProjectOpened")
    - spawn(Session, "поиск спасённого")
    - spawn(Session, "недавние проекты")
    - spawn(Session, "чтение сеанса")
    - fact(Layout, "Laid")
    - spawn(Vcs, "текущая ветка")
    - spawn(Vcs, "состояния файлов")
- reply(Session, "Read")
  - to(Session, Files, "Resume")
  - to(Session, Texts, "Resume")
    - to(Texts, Panes, "Resume")
    - to(Texts, Panes, "Focus")
    - to(Texts, Busy, "Begin")
    - spawn(Texts, "открытие файла")
"#;

    const TRACE_3: &str = r#"
- reply(Session, "Rescue")
  - to(Session, Popup, "Ask")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Popup, "ModalKey")
    - to(Popup, Session, "Answered")
      - to(Session, Texts, "Rescued")
        - fact(Texts, "Edited")
        - fact(Texts, "Caret")
"#;

    /// Проект открыт, открыт один `.txt` без правок, сеанс прочитан, было действие; без git,
    /// серверов, проверок.
    fn acted(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")]).open("a.txt").pressed("F9")
    }

    /// Каталог проекта с `.txt` не открыт; прошлый сеанс с одной вкладкой, без раскрытых
    /// каталогов, панель видна; без git, серверов, проверок, спасённого; окружение проверено.
    fn launch(s: Scene) -> Scene {
        s.project(&[("a.txt", "а"), ("sub/b.txt", "б")])
            .unopened()
            .tools(&[])
            .session("tab <проект>/a.txt\n")
    }

    /// Открыт `.txt`, найдено сохранённое после сбоя для него; без серверов, git, проверок.
    fn rescued(s: Scene) -> Scene {
        s.project(&[("a.txt", "диск")])
            .open("a.txt")
            .rescued("a.txt", "правка")
    }

    /// Срок записи после действия.
    fn due(h: &mut Harness) {
        h.advance(std::time::Duration::from_secs(2));
    }

    /// Запуск с каталогом проекта (корень - каталог `a.txt`) и чтение сеанса.
    fn open(h: &mut Harness) {
        let root = h.path("a.txt").parent().expect("корень").to_owned();
        h.send(Source::Loop, FilesMsg::OpenProject(root));
        h.run(Part::Session, READ);
    }

    /// Найденное после сбоя, в окошке "восстановить" (выбрана).
    fn restore(h: &mut Harness) {
        h.run(Part::Session, RESCUE);
        h.key("Enter");
    }

    #[test]
    fn trace_1() {
        let mut h = scenario!(C20, scene: acted, steps: due);
        h.expect_trace(TRACE_1);
        h.run(Part::Session, WRITE);
        let session = std::fs::read_dir(h.state("sessions"))
            .expect("сеансы")
            .count();
        assert_eq!(session, 1);
        assert!(h.state("window").is_file());
    }

    #[test]
    fn trace_2() {
        let mut h = scenario!(C20, scene: launch, steps: open);
        h.expect_trace(TRACE_2);
        h.run(Part::Texts, "открытие файла");
        let panes = h.view::<crate::editor::Panes>();
        assert_eq!(panes.tabs(), [h.path("a.txt")]);
    }

    #[test]
    fn trace_3() {
        let h = scenario!(C20, scene: rescued, steps: restore);
        h.expect_trace(TRACE_3);
        let texts = h.view::<crate::editor::Texts>();
        let text = texts.iter().next().map(|e| e.buffer().snapshot().text());
        assert_eq!(text.as_deref(), Some("правка"));
        h.copies_agree();
    }

    /// Сеанс прежнего корня дочитан после смены проекта: отброшен.
    #[test]
    fn session_of_the_previous_root_is_dropped() {
        let late = |h: &mut Harness| {
            let root = h.path("a.txt").parent().expect("корень").to_owned();
            h.send(Source::Loop, FilesMsg::OpenProject(root));
            let held = h.hold(Part::Session, READ);
            h.send(Source::Loop, FilesMsg::OpenProject(h.path("sub")));
            h.late_reply(held);
        };
        let h = scenario!(C20, scene: launch, steps: late);
        assert!(h.view::<crate::editor::Panes>().tabs().is_empty());
    }

    /// `Texts` упал на вопросе части: `Resynced` всем, запись этого срока - только окно, сеанс
    /// не пишется.
    #[test]
    fn panic_on_keep_writes_the_window_without_the_session() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Texts, Step::Msg("Keep"));
            due(h);
        };
        let mut h = scenario!(C20, scene: acted, steps: fall);
        h.copies_agree();
        h.run(Part::Session, WRITE);
        assert!(h.state("window").is_file());
        assert!(!h.state("sessions").exists());
    }

    /// Поток чтения сеанса упал: сеанс пустой, прочитан - следующая запись его пишет.
    #[test]
    fn lost_session_read_reads_an_empty_session() {
        let lost = |h: &mut Harness| {
            let root = h.path("a.txt").parent().expect("корень").to_owned();
            h.send(Source::Loop, FilesMsg::OpenProject(root));
            h.lose(Part::Session, READ);
        };
        let h = scenario!(C20, scene: launch, steps: lost);
        assert!(h.view::<crate::editor::Panes>().tabs().is_empty());
        assert!(!h.jobs().iter().any(|job| job.name == "открытие файла"));
    }
}
