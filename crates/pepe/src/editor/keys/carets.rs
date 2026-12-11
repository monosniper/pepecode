//! Клавиши нескольких курсоров: Alt+J, Shift+Alt+J, Ctrl+Alt+Shift+J, Ctrl+Alt+стрелки, Esc.

#[cfg(test)]
mod tests {
    use pepe_core::Cursor;

    use crate::app::tests::{press, press_ru, text, with_tab};
    use crate::editor::texts::msg::ScrollAfter;
    use pepe_core::Command;

    #[test]
    fn caret_keys_follow_the_physical_j_and_the_arrows() {
        let (mut app, _events) = with_tab("carets.txt", "foo x foo\nfoo");
        let count = |app: &crate::app::App| crate::app::tests::tab(app, 0).caret_count();
        // Русская раскладка: на месте J - буква "о".
        press_ru(&mut app, "Alt+о");
        assert_eq!(
            crate::app::tests::tab(&app, 0).selected_text().as_deref(),
            Some("foo")
        );
        press_ru(&mut app, "Alt+о");
        assert_eq!(count(&app), 2);
        press_ru(&mut app, "Alt+Shift+о");
        assert_eq!(count(&app), 1);
        press_ru(&mut app, "Ctrl+Alt+Shift+о");
        assert_eq!(count(&app), 3);
        press(&mut app, "Esc");
        assert_eq!(count(&app), 1);
        press(&mut app, "Ctrl+Alt+Down");
        assert_eq!(
            crate::app::tests::tab(&app, 0).cursor(),
            Cursor { line: 1, column: 3 }
        );
        assert_eq!(count(&app), 2);
        app.edit_shown(Command::Type("!".into()), ScrollAfter::Reveal);
        assert_eq!(text(&app), "! x foo\nfoo!");
    }
}
