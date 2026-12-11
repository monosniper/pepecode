//! C31 "Чаты Claude": строка сообщения у `Prompt` по вопросу `Talk`; Enter вне стенограммы -
//! новый чат: `TextsMsg::Open` стенограммы с заголовком, на её `Fact::Opened` - поток чата
//! (`Launched`, `Update`), текст чата - `TextsMsg::Append`. Ctrl+L нет (чаты спрятаны), вход
//! `TalkMsg::Ask` обвязка подаёт от имени `Keymap`; есть ли Claude Code - вопрос `Need`.
//! Поддельный claude пишет одно событие текста и выходит: последний ответ потока - конец чата.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::chat::msg::TalkMsg;
    use crate::chat::view::fake_claude;

    /// Потоки в трассе.
    const READ: &str = "открытие файла";
    const CHAT: &str = "чат";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - to(Keymap, Prompt, "Key")
    ///     - ..
    /// - legacy("предпросмотр")
    /// - legacy("экран настроек")
    /// - legacy("указатель")
    /// - legacy("авторы строк")
    /// - legacy("авторы и изменения")
    /// - legacy("замечания")
    /// - legacy("сервер языка")
    /// - legacy("предпросмотр поиска")
    const TRACE: &str = r#"
- to(Keymap, Talk, "Ask")
  - to(Talk, Need, "Lacking")
    - to(Need, Talk, "Answered")
      - to(Talk, Prompt, "Ask")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Prompt, Talk, "Answered")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Prompt, Talk, "Answered")
      - to(Talk, Texts, "Open")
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
      - to(Servers, Hints, "Answered")
    - legacy("предпросмотр")
    - to(Talk, Busy, "Begin")
    - to(Talk, Disk, "Live")
    - spawn(Talk, "чат")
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
    - to(Цикл, Busy, "Start")
  - legacy("предпросмотр поиска")
- reply(Talk, "Launched")
- reply(Talk, "Update")
  - to(Talk, Texts, "Append")
    - fact(Texts, "Edited")
      - legacy("предпросмотр")
    - fact(Texts, "Caret")
- reply(Talk, "Update")
  - to(Talk, Notice, "Show")
  - to(Talk, Disk, "Live")
  - to(Talk, Busy, "End")
"#;

    /// Показан `.txt`; claude поддельный (команда `sh` со сценарием): отвечает текстом и
    /// выходит; окружение проверено, программа команды есть.
    fn plain(s: Scene) -> Scene {
        let scene = s.project(&[("a.txt", "а")]).open("a.txt");
        scene.settings(&fake_claude("Привет")).tools(&["sh"])
    }

    /// Сообщение набрано в строке, Enter: стенограмма нового чата открыта.
    fn told(h: &mut Harness) {
        h.send(Part::Keymap, TalkMsg::Ask);
        h.key("A");
        h.key("Enter");
        h.run(Part::Texts, READ);
    }

    /// Новый чат: строка, сообщение, стенограмма, ответ claude.
    #[test]
    fn trace() {
        let steps = |h: &mut Harness| {
            told(h);
            h.run(Part::Talk, CHAT);
        };
        scenario!(C31, scene: plain, steps: steps).expect_trace(TRACE);
    }

    /// Ответы чата пришли после закрытия его стенограммы: отброшены.
    #[test]
    fn chat_of_a_closed_script_is_dropped() {
        let closed = |h: &mut Harness| {
            told(h);
            let held = h.hold(Part::Talk, CHAT);
            h.key("Ctrl+W");
            h.late_reply(held);
        };
        scenario!(C31, scene: plain, steps: closed);
    }

    /// `Talk` упал на тексте чата: чаты остановлены, копии сошлись повтором.
    #[test]
    fn panic_on_update_resets_talk_and_copies_agree() {
        let fall = |h: &mut Harness| {
            told(h);
            h.panic_in(Part::Talk, Step::Msg("Update"));
            h.run(Part::Talk, CHAT);
        };
        scenario!(C31, scene: plain, steps: fall).copies_agree();
    }
}
