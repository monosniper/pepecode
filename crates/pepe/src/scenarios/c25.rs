//! C25 "Окошки": спросивший шлёт `PopupMsg::Ask` с видом вопроса и `Asker`, клавиши окошка -
//! `PopupMsg::ModalKey` от `Keymap`, нажатая кнопка - ответ `Pressed` спросившему. Delete в
//! дереве - `FilesMsg::Step`, окошко корзины спрашивает `FileOps`; "В корзину" убирает файл
//! потоком в настоящую корзину (без неё на машине трасса не проверяется). Нажатия мыши в
//! обвязке нет до Т21а.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    /// Поток корзины в трассе.
    const TRASH: &str = "корзина";
    /// Поток чтения каталогов в трассе.
    const LIST: &str = "чтение каталогов";

    const TRACE: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Files, "Step")
    - to(Files, FileOps, "AskTrash")
      - to(FileOps, Popup, "Ask")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Popup, "ModalKey")
    - to(Popup, FileOps, "Answered")
      - spawn(FileOps, "корзина")
- reply(FileOps, "Done")
  - to(FileOps, Texts, "DropClean")
  - to(FileOps, Files, "Reread")
    - spawn(Files, "чтение каталогов")
- reply(Files, "Listed")
"#;

    /// Файл не открыт, выбран в дереве, клавиши у дерева, корень показан.
    fn tree(s: Scene) -> Scene {
        s.project(&[("b.txt", "б")]).tree("b.txt")
    }

    /// Показан `.rs` с правками.
    fn edited(s: Scene) -> Scene {
        s.project(&[("a.rs", "fn a() {}\n")])
            .open("a.rs")
            .edited("a.rs", "fn b() {}\n")
    }

    /// Delete - окошко корзины, Enter - "В корзину", файл убран, корень перечитан.
    fn trash(h: &mut Harness) {
        h.key("Delete");
        h.key("Enter");
        h.run(Part::FileOps, TRASH);
        h.run(Part::Files, LIST);
    }

    #[test]
    fn trace() {
        if !crate::infra::util::machine_trash() {
            return;
        }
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
