//! Клавиши нескольких курсоров: Alt+J, Shift+Alt+J, Ctrl+Alt+Shift+J, Ctrl+Alt+стрелки, Esc.

#[cfg(test)]
mod tests {
    use pepe_core::Cursor;
    use winit::keyboard::ModifiersState;

    use crate::app::App;
    use crate::app::tests::{text, with_tab};
    use crate::editor::commands::ScrollAfter;
    use crate::keymap::pressed::{Pressed, mods};
    use pepe_core::Command;
    use winit::keyboard::Key;
    use winit::keyboard::KeyCode;
    use winit::keyboard::NamedKey;
    use winit::keyboard::PhysicalKey;

    fn press(app: &mut App, modifiers: ModifiersState, key: Key, place: KeyCode) -> bool {
        let pressed = Pressed {
            logical: key,
            physical: PhysicalKey::Code(place),
            text: None,
            repeat: false,
            mods: mods(modifiers),
        };

        app.caret_key(&pressed)
    }

    #[test]
    fn caret_keys_follow_the_physical_j_and_the_arrows() {
        let (mut app, _events) = with_tab("carets.txt", "foo x foo\nfoo");
        let (alt, ctrl, shift) = (
            ModifiersState::ALT,
            ModifiersState::CONTROL,
            ModifiersState::SHIFT,
        );
        // Русская раскладка: на месте J - буква "о".
        let j = || Key::Character("о".into());
        assert!(press(&mut app, alt, j(), KeyCode::KeyJ));
        assert_eq!(
            crate::app::tests::tab(&app, 0).selected_text().as_deref(),
            Some("foo")
        );
        press(&mut app, alt, j(), KeyCode::KeyJ);
        assert_eq!(crate::app::tests::tab(&app, 0).caret_count(), 2);
        press(&mut app, alt | shift, j(), KeyCode::KeyJ);
        assert_eq!(crate::app::tests::tab(&app, 0).caret_count(), 1);
        press(&mut app, alt | shift | ctrl, j(), KeyCode::KeyJ);
        assert_eq!(crate::app::tests::tab(&app, 0).caret_count(), 3);
        let escape = || Key::Named(NamedKey::Escape);
        assert!(press(
            &mut app,
            ModifiersState::empty(),
            escape(),
            KeyCode::Escape
        ));
        assert_eq!(crate::app::tests::tab(&app, 0).caret_count(), 1);
        assert!(!press(
            &mut app,
            ModifiersState::empty(),
            escape(),
            KeyCode::Escape
        ));
        let down = || Key::Named(NamedKey::ArrowDown);
        assert!(press(&mut app, ctrl | alt, down(), KeyCode::ArrowDown));
        assert_eq!(
            crate::app::tests::tab(&app, 0).cursor(),
            Cursor { line: 1, column: 3 }
        );
        assert!(!press(&mut app, alt, down(), KeyCode::ArrowDown));
        app.apply_silently(Command::Type("!".into()), ScrollAfter::Reveal);
        assert_eq!(text(&app), "! x foo\nfoo!");
    }
}
