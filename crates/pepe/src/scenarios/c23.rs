//! C23 "Нехватка и окружение": спросивший шлёт `NeedMsg::Lacking`/`Server` со своим `Asker`,
//! `Need` по итогу проверки окружения отвечает сразу или открывает окошко нехватки
//! (`PopupMsg::Ask`), кнопка - ответ спросившему; "Проверить снова" - `NeedMsg::Survey`, свой
//! поток проверки, `Surveyed`. Вопрос `Servers` задаёт старый путь `prepare_server` (Т7а, мост
//! "сервер языка" у `Texts`); подготовка сервера после ответа - поток старого пути
//! (`CommandReady`). Экран настроек - старый путь клавиш (Т15в): щелчка мыши в обвязке нет до
//! Т21а, "Проверить снова" нажимает Enter.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, ModalSpot, Part, Scene, Step, scenario};
    use crate::chrome::popup::msg::PopupMsg;
    use crate::editor::texts::msg::{How, TextsMsg};

    /// Потоки в трассе.
    const READ: &str = "открытие файла";
    const SURVEY: &str = "проверка окружения";

    /// Кнопка "Установить" окошка нехватки.
    const GO: usize = 1;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста. Вопрос
    /// `Hints` о структуре (`to(Hints, Servers, "Ask")`) задаёт старый путь `Servers` без записи
    /// (Т9а), вопрос `Server` - старый путь `prepare_server` под мостом `Texts` (Т7а): храповик К11.
    /// - legacy("экран настроек")
    /// - legacy("указатель")
    /// - legacy("авторы строк")
    /// - legacy("предпросмотр")
    /// - legacy("авторы и изменения")
    /// - legacy("замечания")
    /// - legacy("сервер языка")
    ///   - ..
    /// - legacy("предпросмотр поиска")
    /// - legacy("чат стенограммы")
    const TRACE_1: &str = r#"
- to(Files, Texts, "Open")
  - to(Texts, History, "Left")
  - to(Texts, Panes, "Focus")
  - to(Texts, Busy, "Begin")
  - spawn(Texts, "открытие файла")
- reply(Texts, "Loaded")
  - to(Texts, Busy, "End")
  - to(Texts, Disk, "Stamp")
  - fact(Texts, "Opened")
    - spawn(Parse, "подсветка")
  - to(Texts, Panes, "Put")
    - to(Panes, History, "Left")
    - legacy("экран настроек")
    - fact(Panes, "Shown")
      - fact(Texts, "Caret")
    - legacy("указатель")
    - legacy("авторы строк")
      - to(Цикл, Vcs, "Blame")
        - spawn(Vcs, "авторы строк")
    - legacy("предпросмотр")
  - legacy("авторы и изменения")
    - to(Цикл, Vcs, "Blame")
      - spawn(Vcs, "авторы строк")
    - to(Цикл, Vcs, "Diff")
  - legacy("замечания")
  - legacy("сервер языка")
    - to(Servers, Need, "Server")
      - to(Need, Popup, "Ask")
  - legacy("предпросмотр поиска")
  - legacy("чат стенограммы")
    - to(Цикл, Talk, "ScriptShown")
- to(Mouse, Popup, "ModalPress")
  - to(Popup, Need, "Answered")
    - to(Need, Servers, "Answered")
      - to(Servers, Busy, "Begin")
      - spawn(Servers, "сервер языка")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста. Экран
    /// настроек - старый путь клавиш (Т15в), щелчка обвязки нет до Т21а: храповик К11.
    /// - legacy("клавиша")
    const TRACE_2: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Panes, "Cover")
      - fact(Panes, "Shown")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Panes, "Cover")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Panes, "Cover")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Panes, "Cover")
    - to(Цикл, Busy, "Start")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Panes, "Cover")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Panes, "Cover")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Need, "Survey")
      - to(Need, Busy, "Begin")
      - spawn(Need, "проверка окружения")
- reply(Need, "Surveyed")
  - to(Need, Busy, "End")
"#;

    /// Проект без git, показан `.txt`, `.ts` не открыт; окружение проверено: есть node и npm,
    /// сервера TypeScript нет.
    fn typescript(s: Scene) -> Scene {
        (s.project(&[("a.txt", "а"), ("b.ts", "let b = 1;\n")])
            .open("a.txt"))
        .tools(&["node", "npm"])
    }

    /// `.ts` из дерева: сервер ставит редактор - окошко; "Установить" - разрешено, сервер
    /// готовится.
    fn open_and_allow(h: &mut Harness) {
        let path = h.path("b.ts");
        let how = How::default();
        h.send(
            Part::Files,
            TextsMsg::Open {
                path,
                at: None,
                how,
            },
        );
        h.run(Part::Texts, READ);
        h.send(Part::Mouse, PopupMsg::ModalPress(ModalSpot::Button(GO)));
    }

    /// Экран настроек на разделе "Окружение": первая строка - "Проверить снова", Enter.
    fn recheck(h: &mut Harness) {
        h.key("Ctrl+Comma");
        for _ in 0..5 {
            h.key("Tab");
        }
        h.key("Enter");
        h.run(Part::Need, SURVEY);
    }

    #[test]
    fn trace_1() {
        scenario!(C23, scene: typescript, steps: open_and_allow).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        scenario!(C23, scene: typescript, steps: recheck).expect_trace(TRACE_2);
    }

    /// Проверка окружения ответила после сброса `Need`: ответ отброшен, знак проверки погас.
    #[test]
    fn survey_answered_after_the_reset_is_dropped() {
        let late = |h: &mut Harness| {
            h.key("Ctrl+Comma");
            for _ in 0..5 {
                h.key("Tab");
            }
            h.key("Enter");
            let held = h.hold(Part::Need, SURVEY);
            h.panic_in(Part::Need, Step::Msg("Survey"));
            h.key("Enter");
            h.late_reply(held);
        };
        scenario!(C23, scene: typescript, steps: late);
    }

    /// `Need` упал на ответе окошка: окошко снято, вопрос `Servers` забыт, сервер не готовится.
    #[test]
    fn panic_on_the_answer_resets_need_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Need, Step::Msg("Answered"));
            open_and_allow(h);
        };
        scenario!(C23, scene: typescript, steps: fall).copies_agree();
    }
}
