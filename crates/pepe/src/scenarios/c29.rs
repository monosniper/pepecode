//! C29 "Дерево файлов": чтение каталога (`FilesMsg::List` -> поток -> `Listed`). Клавиши дерева -
//! старый путь строки `Keymap` (`legacy("клавиша")`, Т17в); щелчок обвязке недоступен до Т21а,
//! его заменяют клавиши (трасса протокола - щелчок, храповик К11).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    /// Поток чтения каталога в трассе.
    const LIST: &str = "чтение каталога";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    /// - legacy("клавиша")
    /// - legacy("клавиша")
    ///   - ..
    const TRACE_1: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Files, "List")
      - to(Files, Busy, "Begin")
      - spawn(Files, "чтение каталога")
- reply(Files, "Listed")
  - to(Files, Busy, "End")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    /// - legacy("клавиша")
    /// - legacy("клавиша")
    /// - legacy("клавиша")
    ///   - ..
    /// - legacy("мигание")
    const TRACE_2: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Цикл, Texts, "Open")
      - to(Texts, Panes, "Focus")
        - legacy("мигание")
      - to(Texts, Busy, "Begin")
      - spawn(Texts, "открытие файла")
"#;

    /// Проект: свёрнутый каталог только с файлами и не открытый `.txt`; клавиши у редактора.
    fn scene(s: Scene) -> Scene {
        s.project(&[("src/a.txt", "а"), ("b.txt", "б")])
    }

    /// Клавиши - дереву, выбран каталог, раскрыт: его чтение ждёт.
    fn unfold(h: &mut Harness) {
        h.key("Alt+1");
        h.key("Down");
        h.key("Right");
    }

    fn read(h: &mut Harness) {
        unfold(h);
        h.run(Part::Files, LIST);
    }

    /// Файл выбран и открыт: дальше - C1.
    fn open(h: &mut Harness) {
        h.key("Alt+1");
        h.key("Down");
        h.key("Down");
        h.key("Enter");
    }

    /// Каталог свёрнут и раскрыт заново, пока читался: первое чтение устарело.
    fn reread(h: &mut Harness) {
        unfold(h);
        let first = h.hold(Part::Files, LIST);
        h.key("Left");
        h.key("Right");
        h.run(Part::Files, LIST);
        h.late_reply(first);
    }

    fn fall(h: &mut Harness) {
        unfold(h);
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
