//! C25 "Окошки": спросивший шлёт `PopupMsg::Ask` с видом вопроса и `Asker`, клавиши окошка -
//! `PopupMsg::ModalKey` от `Keymap`, нажатая кнопка - ответ `Pressed` спросившему. Delete в
//! дереве - строка старого пути (`legacy("клавиша")`, Т17в, Т6а), окошко корзины открывает старый
//! путь `FileOps` (Т6а); "В корзину" убирает файл старым потоком в настоящую корзину, поэтому
//! трасса нажимает "Отмена" (Esc). Нажатия мыши в обвязке нет до Т21а.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`.
    /// - legacy("клавиша")
    /// - legacy("клавиша")
    /// - legacy("клавиша")
    ///   - to(Keymap, Files, "Step")
    ///     - to(Files, FileOps, "AskTrash")
    ///       - to(FileOps, Popup, "Ask")
    const TRACE: &str = r#"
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
  - to(Keymap, Popup, "ModalKey")
"#;

    /// Проект с не открытым `.txt`, клавиши у редактора.
    fn tree(s: Scene) -> Scene {
        s.project(&[("b.txt", "б")])
    }

    /// Показан `.rs` с правками.
    fn edited(s: Scene) -> Scene {
        s.project(&[("a.rs", "fn a() {}\n")])
            .open("a.rs")
            .edited("a.rs", "fn b() {}\n")
    }

    /// Файл выбран в дереве, Delete - окошко корзины, Esc - отмена.
    fn trash(h: &mut Harness) {
        h.key("Alt+1");
        h.key("Down");
        h.key("Delete");
        h.key("Esc");
    }

    #[test]
    fn trace() {
        scenario!(C25, scene: tree, steps: trash).expect_trace(TRACE);
    }

    /// Подсветка набранного ждёт; вкладку закрыли "не сохранять" в окошке о правках: цвета
    /// закрытого текста отброшены.
    #[test]
    fn colors_of_a_text_dropped_in_the_question_are_dropped() {
        let closed = |h: &mut Harness| {
            h.key("B");
            let held = h.hold(Part::Parse, HIGHLIGHT);
            h.key("Ctrl+W");
            h.key("Right");
            h.key("Enter");
            h.late_reply(held);
        };
        scenario!(C25, scene: edited, steps: closed);
    }

    /// `Popup` упал на клавише окошка: окошко снято без ответа, спросивший `Guard` забыл
    /// вопрос, вкладка с правками цела.
    #[test]
    fn panic_on_modal_key_resets_popup_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.key("Ctrl+W");
            h.panic_in(Part::Popup, Step::Msg("ModalKey"));
            h.key("Enter");
        };
        scenario!(C25, scene: edited, steps: fall).copies_agree();
    }
}
