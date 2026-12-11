//! C15 "Поиск в файле и замена": Ctrl+F -> `SearchMsg::Open` -> строка у `Prompt` по вопросу
//! (`PromptMsg::Ask`); набранное - ответ `Typing` -> поток поиска -> `Found` -> `TextsMsg::Select`
//! ближайшего (первый переход пишет уход в историю). Клавиши строки - старый путь `Prompt`
//! (`legacy("клавиша")`, Т12а): F3 в поле - ответ `Typed`, протокол - `SearchMsg::Jump` от
//! `Keymap`.

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};

    /// Поток поиска в файле в трассе.
    const FIND: &str = "поиск в файле";

    /// Мосты (3.12): записи трассы протокола на месте `legacy`, `- ..` - дети моста.
    /// - legacy("клавиша")
    ///   - to(Keymap, Prompt, "Key")
    ///     - ..
    /// - legacy("клавиша")
    ///   - to(Keymap, Search, "Jump")
    ///     - to(Search, Texts, "Select")
    ///       - fact(Texts, "Caret")
    const TRACE: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Search, "Open")
    - to(Search, Prompt, "Ask")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Prompt, Search, "Answered")
      - to(Search, Busy, "Begin")
      - spawn(Search, "поиск в файле")
- reply(Search, "Found")
  - to(Search, Busy, "End")
  - to(Search, Texts, "Select")
    - to(Texts, History, "Left")
    - fact(Texts, "Caret")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - legacy("клавиша")
    - to(Prompt, Search, "Answered")
      - to(Search, Texts, "Select")
        - fact(Texts, "Caret")
"#;

    /// Показан `.txt` без серверов, строка поиска закрыта, предпросмотра нет; курсор в начале.
    fn plain(s: Scene) -> Scene {
        s.project(&[("a.txt", "x a\ny a\n")]).open("a.txt")
    }

    fn typed(h: &mut Harness) {
        h.key("Ctrl+F");
        h.key("A");
    }

    fn found_and_next(h: &mut Harness) {
        typed(h);
        h.run(Part::Search, FIND);
        h.key("F3");
    }

    #[test]
    fn trace() {
        scenario!(C15, scene: plain, steps: found_and_next).expect_trace(TRACE);
    }

    /// Строка закрыта, пока поток искал: найденное отброшено.
    #[test]
    fn found_after_the_prompt_closed_is_dropped() {
        let closed = |h: &mut Harness| {
            typed(h);
            let held = h.hold(Part::Search, FIND);
            h.key("Esc");
            h.late_reply(held);
        };
        scenario!(C15, scene: plain, steps: closed);
    }

    /// `Search` упал на найденном: строка поиска закрыта, подпись поиска погасла, копии сошлись.
    #[test]
    fn panic_on_found_resets_search_and_copies_agree() {
        let fall = |h: &mut Harness| {
            h.panic_in(Part::Search, Step::Msg("Found"));
            typed(h);
            h.run(Part::Search, FIND);
            h.key("F3");
        };
        scenario!(C15, scene: plain, steps: fall).copies_agree();
    }

    /// Поток поиска упал: подпись поиска гаснет, найденного нет.
    #[test]
    fn fallen_search_thread_clears_the_sign() {
        let lose = |h: &mut Harness| {
            typed(h);
            h.lose(Part::Search, FIND);
        };
        let h = scenario!(C15, scene: plain, steps: lose);
        assert!(h.jobs().is_empty());
    }
}
