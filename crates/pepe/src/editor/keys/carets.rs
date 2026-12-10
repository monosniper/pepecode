//! Клавиши нескольких курсоров: Alt+J, Shift+Alt+J, Ctrl+Alt+Shift+J, Ctrl+Alt+стрелки, Esc.

use pepe_core::Command;
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

use crate::{app::App, editor::commands::ScrollAfter};

impl App {
    /// Клавиша `key` на месте `place` для нескольких курсоров в показанном тексте; `true` -
    /// клавиша взята. J - по месту клавиши: сочетание не зависит от раскладки.
    pub(super) fn caret_key(&mut self, key: &Key, place: PhysicalKey) -> bool {
        let busy = self.chrome.setup_shown()
            || crate::project::welcome::is_welcome(&self.files, &self.tabs)
            || self.busy.opening()
            || self.files.browsing()
            || self.find.listing();
        let Some(editor) = self.tabs.shown().filter(|_| !busy) else {
            return false;
        };
        let modifiers = self.mouse.modifiers();
        let (ctrl, alt, shift) = (
            modifiers.control_key(),
            modifiers.alt_key(),
            modifiers.shift_key(),
        );
        let j = alt && place == PhysicalKey::Code(KeyCode::KeyJ);
        let command = match key {
            _ if j && ctrl && shift => Command::SelectEvery,
            _ if j && !ctrl && shift => Command::DropLast,
            _ if j && !ctrl => Command::SelectNext,
            Key::Named(NamedKey::ArrowUp) if ctrl && alt => Command::CaretLine(-1),
            Key::Named(NamedKey::ArrowDown) if ctrl && alt => Command::CaretLine(1),
            Key::Named(NamedKey::Escape) if editor.caret_count() > 1 => Command::SingleCaret,
            _ => return false,
        };
        self.apply_silently(command, ScrollAfter::Reveal);

        true
    }
}

#[cfg(test)]
mod tests {
    use pepe_core::Cursor;
    use winit::keyboard::ModifiersState;

    use super::*;
    use crate::app::tests::{text, with_tab};

    fn press(app: &mut App, modifiers: ModifiersState, key: Key, place: KeyCode) -> bool {
        app.mouse.modifiers_changed(modifiers);

        app.caret_key(&key, PhysicalKey::Code(place))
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
        assert_eq!(app.tabs[0].selected_text().as_deref(), Some("foo"));
        press(&mut app, alt, j(), KeyCode::KeyJ);
        assert_eq!(app.tabs[0].caret_count(), 2);
        press(&mut app, alt | shift, j(), KeyCode::KeyJ);
        assert_eq!(app.tabs[0].caret_count(), 1);
        press(&mut app, alt | shift | ctrl, j(), KeyCode::KeyJ);
        assert_eq!(app.tabs[0].caret_count(), 3);
        let escape = || Key::Named(NamedKey::Escape);
        assert!(press(
            &mut app,
            ModifiersState::empty(),
            escape(),
            KeyCode::Escape
        ));
        assert_eq!(app.tabs[0].caret_count(), 1);
        assert!(!press(
            &mut app,
            ModifiersState::empty(),
            escape(),
            KeyCode::Escape
        ));
        let down = || Key::Named(NamedKey::ArrowDown);
        assert!(press(&mut app, ctrl | alt, down(), KeyCode::ArrowDown));
        assert_eq!(app.tabs[0].cursor(), Cursor { line: 1, column: 3 });
        assert!(!press(&mut app, alt, down(), KeyCode::ArrowDown));
        app.apply_silently(Command::Type("!".into()), ScrollAfter::Reveal);
        assert_eq!(text(&app), "! x foo\nfoo!");
    }
}
