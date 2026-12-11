//! C26 "Клавиши": цикл пишет `Fact::Acted` и шлёт `KeymapMsg::Key` со слоями всех компонентов;
//! `Keymap` находит действие слоя по раскладке и шлёт сообщение владельцу. Строки, чьи владельцы
//! ещё без сообщений, - старый путь (`legacy("клавиша")`, метки владельцев - в `App::keyed`).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::texts::msg::TextsMsg;

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("дополнение")
    const TRACE_1: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Texts, "Apply")
    - to(Texts, Notice, "Clear")
    - fact(Texts, "Edited")
    - fact(Texts, "Caret")
      - legacy("дополнение")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - to(Keymap, Search, "Open")
    const TRACE_2: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
"#;

    /// Показан `.txt`: язык не определён, без серверов, git, проверок, строк ввода, подсказок.
    fn plain(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")]).open("a.txt")
    }

    /// Проект открыт, текстов нет.
    fn project(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")])
    }

    #[test]
    fn trace_1() {
        scenario!(C26, scene: plain, steps: |h: &mut Harness| h.key("B")).expect_trace(TRACE_1);
    }

    #[test]
    fn trace_2() {
        let find = |h: &mut Harness| h.key("Ctrl+Shift+F");
        scenario!(C26, scene: project, steps: find).expect_trace(TRACE_2);
    }

    /// Текст закрыт, пока поток разбирал набранное: цвета отброшены.
    #[test]
    fn colors_of_a_text_closed_after_a_key_are_dropped() {
        let closed = |h: &mut Harness| {
            h.key("B");
            let held = h.hold(Part::Parse, HIGHLIGHT);
            let path = h.path("a.rs");
            h.send(Part::Guard, TextsMsg::Drop(vec![path]));
            h.late_reply(held);
        };
        let scene = |s: Scene| s.project(&[("a.rs", "fn a() {}\n")]).open("a.rs");
        scenario!(C26, scene: scene, steps: closed);
    }

    /// `Keymap` упал на нажатии: оно потеряно, следующее идёт как обычно.
    #[test]
    fn panic_on_key_resets_keymap_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Keymap, Step::Msg("Key"));
            h.key("B");
            h.key("C");
        };
        scenario!(C26, scene: plain, steps: fall).copies_agree();
    }
}
