//! C30 "Просмотрщики": картинка, видео, PDF и архив - `Viewers` читает вид своими потоками
//! (`Decoded`, `Video`, `ArchiveListed`, `PdfOpened`, `PdfPage`), масштабирует картинку, листает
//! и распаковывает по `ViewersMsg::{Act, Press, Pan, Wheel}`, отказы и итог распаковки -
//! `NoticeMsg`. Нехватка программы - мост `Need` (Т7б); клавиши слоя `Viewer` - строка старого
//! пути `App::keyed` (Т16в); колесо и нажатие мыши обвязка подаёт сообщением от имени `Mouse` до
//! Т21а.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::pointer::msg::WheelInput;
    use crate::editor::texts::msg::{How, TextsMsg};
    use crate::viewers::msg::{Pane, ViewersMsg};

    /// Потоки в трассе.
    const READ: &str = "открытие файла";
    const LIST: &str = "чтение архива";
    const FRAME: &str = "кадр видео";

    /// Колесо над видом: `Mouse` до Т21а - сообщение обвязки.
    const TRACE_1: &str = r#"
- to(Mouse, Viewers, "Wheel")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - ..
    /// - legacy("нехватка")
    ///   - to(Viewers, Need, "Lacking")
    ///     - to(Need, Popup, "Ask")
    const TRACE_2: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Viewers, "Act")
      - legacy("нехватка")
        - spawn(Viewers, "распаковка")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("экран настроек")
    /// - legacy("указатель")
    /// - legacy("авторы строк")
    /// - legacy("предпросмотр")
    /// - legacy("авторы и изменения")
    /// - legacy("замечания")
    /// - legacy("грамматика")
    /// - legacy("сервер языка")
    /// - legacy("предпросмотр поиска")
    /// - legacy("чат стенограммы")
    /// - legacy("нехватка")
    ///   - to(Viewers, Need, "Lacking")
    ///     - to(Need, Popup, "Ask")
    const TRACE_3: &str = r#"
- to(Files, Texts, "Open")
  - to(Texts, History, "Left")
  - to(Texts, Panes, "Focus")
  - to(Texts, Busy, "Begin")
  - spawn(Texts, "открытие файла")
- reply(Texts, "Loaded")
  - to(Texts, Busy, "End")
  - to(Texts, Disk, "Stamp")
  - fact(Texts, "Opened")
    - to(Viewers, Busy, "Begin")
    - spawn(Viewers, "кадр видео")
  - to(Texts, Panes, "Put")
    - to(Panes, History, "Left")
    - legacy("экран настроек")
    - fact(Panes, "Shown")
      - fact(Texts, "Caret")
    - legacy("указатель")
    - legacy("авторы строк")
    - legacy("предпросмотр")
  - legacy("авторы и изменения")
    - to(Цикл, Vcs, "Diff")
  - legacy("замечания")
  - legacy("грамматика")
  - legacy("сервер языка")
  - legacy("предпросмотр поиска")
  - legacy("чат стенограммы")
    - to(Цикл, Talk, "ScriptShown")
- reply(Viewers, "Video")
  - to(Viewers, Busy, "End")
  - to(Viewers, Notice, "Fail")
  - legacy("нехватка")
    - to(Цикл, Popup, "Close")
"#;

    /// Показан `.png`.
    fn picture(s: Scene) -> Scene {
        s.project(&[("a.png", "")]).open("a.png")
    }

    /// Показан `.7z`; окружение не проверено: на открытии нехватки нет (список `.7z` не читается
    /// без программы всегда, и проверенное окружение спросило бы о ней раньше Enter).
    fn archive(s: Scene) -> Scene {
        s.project(&[("a.7z", ""), ("b.zip", "")]).open("a.7z")
    }

    /// Показан `.txt`, видео не открыто; ffprobe и ffmpeg нет.
    fn video(s: Scene) -> Scene {
        (s.project(&[("a.txt", "а"), ("clip.mp4", "")]).open("a.txt")).tools(&[])
    }

    fn open(h: &mut Harness, name: &str) {
        let path = h.path(name);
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
    }

    /// Колесо над картинкой показанной вкладки.
    #[test]
    fn trace_1() {
        let steps = |h: &mut Harness| {
            let (pane, at, wheel) = (Pane::Own, (100.0, 100.0), WheelInput::Push(1.0));
            h.send(Part::Mouse, ViewersMsg::Wheel { pane, at, wheel });
        };
        scenario!(C30, scene: picture, steps: steps).expect_trace(TRACE_1);
    }

    /// Enter на архиве: распаковке нужна программа.
    #[test]
    fn trace_2() {
        let steps = |h: &mut Harness| h.key("Enter");
        scenario!(C30, scene: archive, steps: steps).expect_trace(TRACE_2);
    }

    /// Открытие не открытого `.mp4` без ffmpeg.
    #[test]
    fn trace_3() {
        let steps = |h: &mut Harness| {
            open(h, "clip.mp4");
            h.run_all();
        };
        scenario!(C30, scene: video, steps: steps).expect_trace(TRACE_3);
    }

    /// Список архива пришёл после закрытия его вкладки: отброшен.
    #[test]
    fn listing_of_a_closed_archive_is_dropped() {
        let closed = |h: &mut Harness| {
            open(h, "b.zip");
            let held = h.hold(Part::Viewers, LIST);
            let path = h.path("b.zip");
            h.send(Part::Guard, TextsMsg::Drop(vec![path]));
            h.late_reply(held);
        };
        scenario!(C30, scene: archive, steps: closed);
    }

    /// Кадр видео пришёл после закрытия его вкладки: отброшен, работа кадра погасла с вкладкой.
    #[test]
    fn frame_of_a_closed_video_is_dropped() {
        let closed = |h: &mut Harness| {
            open(h, "clip.mp4");
            let held = h.hold(Part::Viewers, FRAME);
            let path = h.path("clip.mp4");
            h.send(Part::Guard, TextsMsg::Drop(vec![path]));
            h.late_reply(held);
        };
        scenario!(C30, scene: video, steps: closed);
    }

    /// `Viewers` упал на Enter: виды забыты и читаются заново по повтору `Resynced`.
    #[test]
    fn panic_on_act_resets_viewers_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Viewers, Step::Msg("Act"));
            h.key("Enter");
            h.run(Part::Viewers, LIST);
        };
        scenario!(C30, scene: archive, steps: fall).copies_agree();
    }
}
