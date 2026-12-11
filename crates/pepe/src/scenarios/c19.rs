//! C19 "Смена проекта": выбор недавнего проекта в меню проекта - ответ меню `Session`; без
//! правок сеанс пишется сразу (части по вопросу, C20), `FilesMsg::OpenProject` - `Files` пишет
//! `ProjectClosing` (тексты, вкладки, история, поиск, строка, экран настроек, проверки, серверы,
//! сеанс забывают прежний проект), читает корень, ставит заголовок окна и пишет
//! `ProjectOpened`. Нажатия мыши в обвязке нет до Т21а: кнопку проекта заменяет сообщение
//! `Session` от имени `Mouse`, выбор пункта - клавиша меню.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::files::msg::FilesMsg;
    use crate::project::msg::SessionMsg;

    /// Поток чтения каталога в трассе.
    const LIST: &str = "чтение каталога";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`.
    /// - legacy("указатель")
    const TRACE: &str = r#"
- to(Mouse, Session, "ProjectMenu")
  - to(Session, Popup, "Show")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Popup, "Key")
    - to(Popup, Session, "Answered")
      - to(Session, Texts, "Keep")
        - to(Texts, Session, "Answered")
      - to(Session, Panes, "Keep")
        - to(Panes, Session, "Answered")
      - to(Session, Files, "Keep")
        - to(Files, Session, "Answered")
      - to(Session, Layout, "Keep")
        - to(Layout, Session, "Answered")
          - spawn(Session, "запись сеанса")
          - to(Session, Files, "OpenProject")
            - fact(Files, "ProjectClosing")
              - fact(Texts, "Closed")
              - fact(Panes, "Shown")
              - legacy("указатель")
            - to(Files, Layout, "ShowPanel")
            - to(Files, Files, "List")
              - to(Files, Busy, "Begin")
              - spawn(Files, "чтение каталога")
            - window(Files, "Title")
            - fact(Files, "ProjectOpened")
              - spawn(Session, "поиск спасённого")
              - spawn(Session, "недавние проекты")
              - spawn(Session, "чтение сеанса")
              - spawn(Vcs, "текущая ветка")
              - spawn(Vcs, "состояния файлов")
"#;

    /// Открыт один `.txt` без правок, сеанс прочитан, панель файлов видна; недавний проект в
    /// меню проекта; без git, серверов, проверок.
    fn scene(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")])
            .open("a.txt")
            .recent(&["/pepe-other"])
    }

    /// Кнопка проекта в заголовке и Enter на недавнем проекте.
    fn switch(h: &mut Harness) {
        h.send(Part::Mouse, SessionMsg::ProjectMenu { at: (10.0, 10.0) });
        h.key("Enter");
    }

    #[test]
    fn trace() {
        scenario!(C19, scene: scene, steps: switch).expect_trace(TRACE);
    }

    /// Каталог прежнего проекта дочитан после смены: строки отброшены.
    #[test]
    fn listing_of_the_previous_project_is_dropped() {
        let late = |h: &mut Harness| {
            let dir = h.path("");
            h.send(Part::Files, FilesMsg::List { dir, quiet: true });
            let held = h.hold(Part::Files, LIST);
            switch(h);
            h.late_reply(held);
        };
        scenario!(C19, scene: scene, steps: late);
    }

    /// `Files` упал на открытии проекта: `ProjectClosing` не ушёл, проект и вкладки прежние,
    /// копии согласованы.
    #[test]
    fn panic_on_open_project_keeps_the_project_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Files, Step::Msg("OpenProject"));
            switch(h);
        };
        let h = scenario!(C19, scene: scene, steps: fall);
        assert_eq!(h.view::<crate::editor::Panes>().tabs().len(), 1);
        h.copies_agree();
    }
}
