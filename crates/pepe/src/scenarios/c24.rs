//! C24 "Меню": владелец места строит меню по своим данным - меню с данными (`PopupMsg::Show` с
//! вопросом, выбор - ответ спросившему) или меню действий (`PopupMsg::Offer`, выбор -
//! `KeymapMsg::Act`, дальше таблица клавиш). Нажатия мыши в обвязке нет до Т21а: правую кнопку
//! заменяет сообщение владельцу места от имени `Mouse`, выбор пункта - клавиши меню (старый путь
//! `legacy("клавиша")` до Т19в); пункт меню вкладки и действие меню - старым путём до Т19в.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::editor::panes::msg::PanesMsg;
    use crate::editor::texts::msg::TextsMsg;

    /// Поток подсветки в трассе.
    const HIGHLIGHT: &str = "подсветка";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - to(Keymap, Popup, "Key")
    /// - legacy("клавиша")
    ///   - to(Keymap, Popup, "Key")
    ///     - ..
    /// - legacy("пункт меню вкладки")
    ///   - to(Panes, Board, "Copy")
    ///     - to(Board, Panes, "Answered")
    ///       - to(Panes, Notice, "Done")
    const TRACE_1: &str = r#"
- to(Mouse, Panes, "TabMenu")
  - to(Panes, Popup, "Show")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Popup, Panes, "Answered")
      - legacy("пункт меню вкладки")
"#;

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - to(Keymap, Popup, "Key")
    /// - legacy("клавиша")
    ///   - to(Keymap, Popup, "Key")
    /// - legacy("клавиша")
    ///   - to(Keymap, Popup, "Key")
    ///     - ..
    /// - legacy("пункт меню")
    ///   - to(Keymap, Texts, "Exchange")
    ///     - to(Texts, Board, "Copy")
    ///       - to(Board, Texts, "Answered")
    const TRACE_2: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Texts, "Apply")
    - to(Texts, Notice, "Clear")
    - fact(Texts, "Caret")
- to(Mouse, Texts, "ContextMenu")
  - to(Texts, Popup, "Offer")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Popup, Keymap, "Act")
      - legacy("пункт меню")
"#;

    /// Показан `.txt`: язык не определён, без серверов, git, проверок.
    fn plain(s: Scene) -> Scene {
        s.project(&[("a.txt", "а")]).open("a.txt")
    }

    /// Правая кнопка в показанном тексте.
    fn text_menu(h: &mut Harness) {
        let at = (10.0, 10.0);
        let (pointed, docs) = (None, None);
        h.send(Part::Mouse, TextsMsg::ContextMenu { at, pointed, docs });
    }

    /// Меню вкладки, последний пункт - "Копировать имя".
    #[test]
    fn trace_1() {
        let steps = |h: &mut Harness| {
            let at = (10.0, 10.0);
            h.send(Part::Mouse, PanesMsg::TabMenu { index: 0, at });
            h.key("End");
            h.key("Enter");
        };
        scenario!(C24, scene: plain, steps: steps).expect_trace(TRACE_1);
    }

    /// Меню текста при выделении, пункт "Копировать".
    #[test]
    fn trace_2() {
        let steps = |h: &mut Harness| {
            h.key("Ctrl+A");
            text_menu(h);
            h.key("Down");
            h.key("Down");
            h.key("Enter");
        };
        scenario!(C24, scene: plain, steps: steps).expect_trace(TRACE_2);
    }

    /// Текст закрыт, пока поток разбирал набранное; меню текста открыто: цвета отброшены.
    #[test]
    fn colors_of_a_text_closed_under_its_menu_are_dropped() {
        let closed = |h: &mut Harness| {
            h.key("B");
            let held = h.hold(Part::Lang, HIGHLIGHT);
            text_menu(h);
            let path = h.path("a.rs");
            h.send(Part::Guard, TextsMsg::Drop(vec![path]));
            h.late_reply(held);
        };
        let scene = |s: Scene| s.project(&[("a.rs", "fn a() {}\n")]).open("a.rs");
        scenario!(C24, scene: scene, steps: closed);
    }

    /// `Panes` упал на правой кнопке по вкладке: меню нет, вкладки и тексты целы.
    #[test]
    fn panic_on_tab_menu_resets_panes_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Panes, Step::Msg("TabMenu"));
            let at = (10.0, 10.0);
            h.send(Part::Mouse, PanesMsg::TabMenu { index: 0, at });
        };
        scenario!(C24, scene: plain, steps: fall).copies_agree();
    }
}
