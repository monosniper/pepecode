//! C29 "Дерево файлов": нажатие строки - `PanesMsg::Focus` и `FilesMsg::Press` от `Mouse`,
//! отпускание - `FilesMsg::Release`; каталог раскрывается и читается (`FilesMsg::List` -> поток
//! -> `Listed`), файл открывается (`TextsMsg::Open`, C1). Отпускание идёт и старым путём
//! (`legacy("мышь")`: наведение после протяжки, Т21в).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Button, Harness, Mods, Part, Scene, Step, Target, scenario};

    /// Поток чтения каталога в трассе.
    const LIST: &str = "чтение каталога";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("мигание")
    /// - legacy("мышь")
    const TRACE_1: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Mouse, "Press")
  - to(Mouse, Panes, "Focus")
    - legacy("мигание")
  - to(Mouse, Files, "Press")
- to(Цикл, Mouse, "Release")
  - to(Mouse, Files, "Release")
    - to(Files, Busy, "Begin")
    - spawn(Files, "чтение каталога")
  - legacy("мышь")
- reply(Files, "Listed")
  - to(Files, Busy, "End")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("мигание")
    /// - legacy("мышь")
    /// - legacy("мигание")
    const TRACE_2: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Mouse, "Press")
  - to(Mouse, Panes, "Focus")
    - legacy("мигание")
  - to(Mouse, Files, "Press")
- to(Цикл, Mouse, "Release")
  - to(Mouse, Files, "Release")
    - to(Files, Texts, "Open")
      - to(Texts, Panes, "Focus")
        - legacy("мигание")
      - to(Texts, Busy, "Begin")
      - spawn(Texts, "открытие файла")
  - legacy("мышь")
"#;

    /// Проект: свёрнутый каталог только с файлами и не открытый `.txt`; клавиши у редактора.
    fn scene(s: Scene) -> Scene {
        s.project(&[("src/a.txt", "а"), ("b.txt", "б")])
    }

    /// Щелчок по строке `row` дерева.
    fn click(h: &mut Harness, row: usize) {
        let at = h.spot(Target::Row(row));
        h.press(at, Button::Left, Mods::NONE);
        h.release(at);
    }

    fn read(h: &mut Harness) {
        click(h, 0);
        h.run(Part::Files, LIST);
    }

    /// Файл выбран и открыт: дальше - C1.
    fn open(h: &mut Harness) {
        click(h, 1);
    }

    /// Каталог свёрнут и раскрыт заново, пока читался: первое чтение устарело.
    fn reread(h: &mut Harness) {
        click(h, 0);
        let first = h.hold(Part::Files, LIST);
        click(h, 0);
        click(h, 0);
        h.run(Part::Files, LIST);
        h.late_reply(first);
    }

    fn fall(h: &mut Harness) {
        click(h, 0);
        h.panic_in(Part::Files, Step::Msg("Listed"));
        h.run(Part::Files, LIST);
    }

    #[test]
    fn trace_1() {
        scenario!(C29, scene: scene, steps: read).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        scenario!(C29, scene: scene, steps: open).expect_trace(TRACE_2);
    }

    #[test]
    fn reply_to_a_folded_and_reread_folder_is_dropped() {
        scenario!(C29, scene: scene, steps: reread);
    }

    #[test]
    fn panic_on_listed_resets_files_and_copies_agree() {
        scenario!(C29, scene: scene, steps: fall).copies_agree();
    }
}
