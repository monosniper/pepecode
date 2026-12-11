//! Переключатели поиска и замена в файле: строка замены, замена выделенного вхождения
//! с переходом к следующему, замена всех вхождений одной правкой.

#[cfg(test)]
mod tests {
    use crate::editor::texts::msg::ScrollAfter;
    use crate::paint;
    use crate::search::prompt::PromptKind;
    use pepe_core::Command;
    use std::sync::Arc;

    /// Вкладка с текстом `text`, открытый поиск с заменой `with` и найденное в нынешнем тексте.
    fn replacing(text: &str, find: &str, with: &str) -> crate::app::App {
        let (mut app, _events) = crate::app::tests::with_tab("swap.txt", text);
        app.ask_replace(PromptKind::Find);
        app.parts.prompt.type_in(find);
        app.parts.prompt.type_replacement(with);
        let query = app.query().unwrap();
        let snapshot = app.parts.texts[&app.parts.panes[0]].buffer().snapshot();
        app.parts.search.found = Arc::new(snapshot.find(&query, || true).unwrap());
        app.parts.search.found_in = snapshot.revision();

        app
    }

    #[test]
    fn replace_all_in_a_file_is_one_undo_step_and_uses_groups() {
        let mut app = replacing("a1 a2\nb\na3\n", r"a(\d)", "<$1>");
        app.switch(paint::SearchToggle::Regex);
        assert!(app.parts.search.flags.regex);
        let query = app.query().unwrap();
        let snapshot = app.parts.texts[&app.parts.panes[0]].buffer().snapshot();
        app.parts.search.found = Arc::new(snapshot.find(&query, || true).unwrap());
        app.replace_all();
        assert_eq!(crate::app::tests::text(&app), "<1> <2>\nb\n<3>\n");
        assert!(app.edit_at(Command::Undo, ScrollAfter::Stay));
        assert_eq!(crate::app::tests::text(&app), "a1 a2\nb\na3\n");
    }

    #[test]
    fn replace_one_swaps_only_the_selected_match() {
        let mut app = replacing("foo foo\nfoo\n", "foo", "bar");
        app.jump(1);
        app.replace_one();
        assert_eq!(crate::app::tests::text(&app), "foo bar\nfoo\n");
        // Найденное устарело с правкой: пока не найдено заново, замены нет.
        app.jump(1);
        app.replace_one();
        assert_eq!(crate::app::tests::text(&app), "foo bar\nfoo\n");
    }

    #[test]
    fn regex_switch_with_a_bad_pattern_stops_the_search() {
        let (mut app, _events) = crate::app::tests::with_tab("bad.txt", "a(b\n");
        app.ask(PromptKind::Find);
        app.switch(paint::SearchToggle::Regex);
        app.parts.prompt.type_in("a(b");
        assert!(app.query().is_none());
        assert_eq!(
            app.parts.search.bad().as_deref(),
            Some("знак 2: не закрыта (")
        );
        app.switch(paint::SearchToggle::Regex);
        assert!(app.query().is_some() && app.parts.search.bad().is_none());
    }
}
