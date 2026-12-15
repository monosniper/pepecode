//! Ссылки под указателем с Ctrl: адрес, путь файла или имя кода, переход по ним.

#[cfg(test)]
mod tests {
    use pepe_core::Cursor;
    use pepe_lib::lang::nav::code_nav::links::link_at;

    #[test]
    fn link_under_cursor_is_found_for_ctrl_b_and_ctrl_click() {
        let (app, _events) = crate::app::tests::with_tab("a.md", "see https://example.com/x now");
        let text = crate::app::tests::tab(&app, 0).buffer().snapshot();
        let at = |column| link_at(&text, Cursor { line: 0, column });
        assert_eq!(
            at(8).map(|(_, address)| address).as_deref(),
            Some("https://example.com/x")
        );
        assert!(at(1).is_none());
    }
}
