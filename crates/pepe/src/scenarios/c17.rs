//! C17 "Строка ввода и списки": Ctrl+Shift+N -> `SearchMsg::Open { File }` -> строка у `Prompt` по
//! вопросу `Search`; файлы проекта (поток обхода) и ранжирование по набранному (свой поток) -
//! список строке `PromptMsg::Offer` по билету и номеру набора; Enter - ответ `Typed { picked }` ->
//! `TextsMsg::Open`. Список в панели без строки - `PromptMsg::List` по вопросу `Talk` (C31).

#[cfg(test)]
mod tests {
    use crate::app::harness::{Harness, Part, Scene, Step, scenario};
    use crate::chat::msg::TalkMsg;
    use crate::search::prompt::msg::{Hit, PromptMsg};

    type Prompt = crate::search::prompt::Prompt;
    type Panes = crate::editor::panes::Panes;

    /// Потоки трассы.
    const INDEX: &str = "индекс файлов";
    const RANK: &str = "ранжирование";

    const TRACE: &str = r#"
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Search, "Open")
    - to(Search, Prompt, "Ask")
    - to(Search, Busy, "Begin")
    - spawn(Search, "индекс файлов")
    - spawn(Search, "ранжирование")
- reply(Search, "Ranked")
  - to(Search, Prompt, "Offer")
- reply(Search, "Files")
  - to(Search, Busy, "End")
  - spawn(Search, "ранжирование")
- reply(Search, "Ranked")
  - to(Search, Prompt, "Offer")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Prompt, "Key")
    - to(Prompt, Search, "Answered")
      - spawn(Search, "ранжирование")
- reply(Search, "Ranked")
  - to(Search, Prompt, "Offer")
- fact(Цикл, "Acted")
- to(Цикл, Keymap, "Key")
  - to(Keymap, Prompt, "Key")
    - to(Prompt, Search, "Answered")
      - to(Search, Texts, "Open")
        - to(Texts, History, "Left")
        - to(Texts, Panes, "Focus")
        - to(Texts, Busy, "Begin")
        - spawn(Texts, "открытие файла")
"#;

    /// Показан `a.txt` проекта, строка закрыта, список панели скрыт; `b.txt` не открыт.
    fn plain(s: Scene) -> Scene {
        s.project(&[("a.txt", "а"), ("b.txt", "б")]).open("a.txt")
    }

    /// Строка поиска файла: список по пустому, файлы проекта, список заново; набрано "b".
    fn typed(h: &mut Harness) {
        h.key("Ctrl+Shift+N");
        h.run(Part::Search, RANK);
        h.run(Part::Search, INDEX);
        h.run(Part::Search, RANK);
        h.key("B");
        h.run(Part::Search, RANK);
    }

    #[test]
    fn trace() {
        let steps = |h: &mut Harness| {
            typed(h);
            h.key("Enter");
        };
        scenario!(C17, scene: plain, steps: steps).expect_trace(TRACE);
    }

    /// Ранжирование прежнего набора и после закрытия строки отброшено.
    #[test]
    fn ranking_after_the_prompt_closed_is_dropped() {
        let closed = |h: &mut Harness| {
            h.key("Ctrl+Shift+N");
            h.run(Part::Search, INDEX);
            let held = h.hold(Part::Search, RANK);
            h.key("Esc");
            h.late_reply(held);
        };
        let h = scenario!(C17, scene: plain, steps: closed);
        assert!(h.view::<Prompt>().line().is_none());
    }

    /// Упавший обход - пустой список, знак работы гаснет; набор ранжируется дальше.
    #[test]
    fn lost_index_ends_the_busy_sign() {
        let lost = |h: &mut Harness| {
            h.key("Ctrl+Shift+N");
            h.lose(Part::Search, INDEX);
            h.run_all();
        };
        let h = scenario!(C17, scene: plain, steps: lost);
        assert!(h.view::<Prompt>().hits().is_empty());
    }

    /// `Search` упал на ранжировании: его строка закрыта без ответа, знак обхода погас, копии
    /// сошлись повтором.
    #[test]
    fn panic_on_ranked_resets_search_and_closes_its_line() {
        let fall = |h: &mut Harness| {
            h.key("Ctrl+Shift+N");
            h.panic_in(Part::Search, Step::Msg("Ranked"));
            h.run(Part::Search, RANK);
            h.run_all();
        };
        let h = scenario!(C17, scene: plain, steps: fall);
        assert!(h.view::<Prompt>().line().is_none());
        h.copies_agree();
    }

    /// Список в панели по вопросу `Talk`: Enter открывает выбранную строку, список остаётся;
    /// Esc закрывает его, клавиши - редактору.
    #[test]
    fn listing_answers_its_asker_and_stays_until_closed() {
        let listed = |h: &mut Harness| {
            let hits = ["a.txt", "b.txt"].map(|name| Hit::file(name.into(), h.path(name), None));
            h.send(Part::Talk, TalkMsg::Chats(hits.to_vec()));
            assert!(h.view::<Prompt>().listing() && h.view::<Panes>().browsing());
            h.key("Down");
            h.key("Enter");
            h.run_all();
            assert!(h.view::<Prompt>().listing());
            h.key("Esc");
        };
        let h = scenario!(C17, scene: plain, steps: listed);
        assert!(!h.view::<Prompt>().listing() && !h.view::<Panes>().browsing());
        assert!(h.view::<Panes>().index_of(&h.path("b.txt")).is_some());
    }

    /// `Talk` упал, пока его список в панели: список закрыт без ответа.
    #[test]
    fn reset_of_the_asker_closes_its_listing() {
        let fall = |h: &mut Harness| {
            let hits = vec![Hit::file("a.txt".into(), h.path("a.txt"), None)];
            h.send(Part::Talk, TalkMsg::Chats(hits));
            h.panic_in(Part::Talk, Step::Msg("List"));
            h.send(Part::Keymap, TalkMsg::List);
        };
        let h = scenario!(C17, scene: plain, steps: fall);
        assert!(!h.view::<Prompt>().listing());
        h.copies_agree();
    }

    /// Строка со своим списком вытесняет список в панели: его спросившему - `Dismissed`.
    #[test]
    fn own_list_line_closes_the_panel_listing() {
        let steps = |h: &mut Harness| {
            let hits = vec![Hit::file("a.txt".into(), h.path("a.txt"), None)];
            h.send(Part::Talk, TalkMsg::Chats(hits));
            h.key("Ctrl+Shift+N");
            h.send(Part::Mouse, PromptMsg::CloseListing);
        };
        let h = scenario!(C17, scene: plain, steps: steps);
        assert!(!h.view::<Prompt>().listing() && h.view::<Prompt>().line().is_some());
    }
}
