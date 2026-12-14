//! C23 "Нехватка и окружение": спросивший шлёт `NeedMsg::Lacking`/`Server` со своим `Asker`,
//! `Need` по итогу проверки окружения отвечает сразу или открывает окошко нехватки
//! (`PopupMsg::Ask`), кнопка - ответ спросившему; "Проверить снова" - строка раздела
//! "Окружение" `NeedMsg::Row` от `Setup`, свой поток проверки, `Surveyed`. Вопрос `Servers` - на
//! `Fact::Opened`, подготовка сервера после ответа - свой поток "сервер языка". Щелчок по строке
//! раздела - сообщение от имени `Mouse`.

#[cfg(test)]
mod tests {
    use crate::app::harness::Spot;
    use crate::app::harness::{Harness, ModalSpot, Part, Scene, Step, scenario};
    use crate::chrome::popup::msg::PopupMsg;
    use crate::chrome::setup::msg::SetupMsg;
    use crate::editor::texts::msg::{How, TextsMsg};

    /// Потоки в трассе.
    const READ: &str = "открытие файла";
    const SURVEY: &str = "проверка окружения";

    /// Кнопка "Установить" окошка нехватки.
    const GO: usize = 1;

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
    - to(Hints, Servers, "Ask")
    - to(Servers, Need, "Server")
      - to(Need, Popup, "Ask")
  - to(Texts, Panes, "Put")
    - to(Panes, History, "Left")
    - fact(Panes, "Shown")
      - fact(Texts, "Caret")
- to(Mouse, Popup, "ModalPress")
  - to(Popup, Need, "Answered")
    - to(Need, Servers, "Answered")
      - to(Servers, Busy, "Begin")
      - spawn(Servers, "сервер языка")
"#;

    const TRACE_2: &str = r#"
- to(Mouse, Setup, "Click")
  - to(Setup, Need, "Row")
    - to(Need, Busy, "Begin")
    - spawn(Need, "проверка окружения")
- reply(Need, "Surveyed")
  - to(Need, Busy, "End")
"#;

    /// Проект без git, показан `.txt`, `.ts` не открыт; окружение проверено: есть node и npm,
    /// сервера TypeScript нет; подсказки в коде выключены.
    fn typescript(s: Scene) -> Scene {
        (s.project(&[("a.txt", "а"), ("b.ts", "let b = 1;\n")])
            .settings("inlay_hints = off\n")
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

    /// Экран настроек открыт на разделе "Окружение".
    fn environment(s: Scene) -> Scene {
        let s = typescript(s).pressed("Ctrl+Comma");
        (0..5).fold(s, |s, _| s.pressed("Tab"))
    }

    /// Щелчок по строке "Проверить снова" (вторая строка раздела).
    fn recheck(h: &mut Harness) {
        h.send(Part::Mouse, SetupMsg::Click(Some(Spot::Row(1, None))));
        h.run(Part::Need, SURVEY);
    }

    #[test]
    fn trace_1() {
        scenario!(C23, scene: typescript, steps: open_and_allow).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        scenario!(C23, scene: environment, steps: recheck).expect_trace(TRACE_2);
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
            h.panic_in(Part::Need, Step::Msg("Key"));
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
