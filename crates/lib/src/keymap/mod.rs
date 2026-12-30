//! Раскладка клавиш: сочетания по умолчанию и переопределения пользователя (`defaults`), действия с
//! текстом и жесты мыши (`edit`), нажатие из окна (`key_press`), вкладка "Клавиши" экрана настроек
//! (`keys_page`, её вид - `keys_page_view`).

mod defaults;
mod edit;
pub mod key_press;
#[cfg(test)]
mod keymap_lint;
pub mod keys_page;
pub mod keys_page_view;

use defaults::changeable;
pub use defaults::{
    ActiveBinding, BindError, Binding, Bindings, DEFAULTS, act, exact_in, find_in, parent, parse,
    shortcuts_in, write,
};
pub use edit::{Gesture, edit};

#[cfg(test)]
mod tests {

    use super::*;
    use pepe_ui::keys::KeyName::*;
    use pepe_ui::keys::{Context, KeyAction, KeyName, Mods, Shortcut};

    fn ctrl(letter: u8) -> Shortcut {
        Shortcut::new(Mods::CTRL, Letter(letter))
    }

    #[test]
    fn values_are_written_and_read_back() {
        for key in KeyName::all() {
            let shortcuts = vec![
                Shortcut::new(Mods::CTRL.with(Mods::SUPER), key),
                Shortcut::new(Mods::NONE, key),
            ];
            assert_eq!(parse(&write(&shortcuts)), Ok(shortcuts), "{key:?}");
        }
        assert_eq!(
            write(&[ctrl(b'D'), Shortcut::new(Mods::ALT, Comma)]),
            "Ctrl+D, Alt+Comma"
        );
        assert_eq!(
            write(&[Shortcut::new(Mods(15), F(5))]),
            "Ctrl+Alt+Shift+Super+F5"
        );
        assert_eq!(
            parse("shift+CTRL+d, alt+s"),
            Ok(vec![
                Shortcut::new(Mods::CTRL.with(Mods::SHIFT), Letter(b'D')),
                Shortcut::new(Mods::ALT, Letter(b'S'))
            ])
        );
        assert_eq!(parse("Ctrl+Comma, Alt+S").unwrap().len(), 2);
        assert_eq!(parse("None"), Ok(Vec::new()));
        assert_eq!(parse("Ctrl+"), Err("Ctrl+".into()));
        assert_eq!(parse("Ctrl+Д"), Err("Ctrl+Д".into()));
        assert_eq!(parse("Hyper+D"), Err("Hyper+D".into()));
        assert_eq!(parse(","), Err(",".into()));
        assert_eq!(Shortcut::new(Mods::CTRL, Comma).to_string(), "Ctrl+,");
        assert_eq!(
            Shortcut::new(Mods::ALT.with(Mods::SHIFT), Left).to_string(),
            "Alt+Shift+←"
        );
        assert_eq!(Shortcut::new(Mods::NONE, NumAdd).to_string(), "Num+");
    }

    /// Сочетание, занятое навсегда, важнее того, которое можно забрать у другого действия.
    #[test]
    fn fixed_shortcut_is_named_before_a_collision() {
        let shift_up = Shortcut::new(Mods::SHIFT, Up);
        let mut bindings = Bindings::default();
        bindings.set(KeyAction::FindCase, vec![shift_up]).unwrap();
        assert_eq!(
            bindings.set(KeyAction::ListOpenAside, vec![shift_up]),
            Err(BindError::TakenByFixed(shift_up, Context::Tree))
        );
    }

    /// Строка настроек, в которой то же, что по умолчанию, - всё равно назначение.
    #[test]
    fn default_shortcut_assigned_by_the_user_is_not_taken() {
        let mut bindings = Bindings::default();
        let own = bindings.shortcuts(KeyAction::EditDuplicate);
        bindings.set(KeyAction::EditDuplicate, own.clone()).unwrap();
        assert!(!bindings.is_changed(KeyAction::EditDuplicate));
        assert_eq!(
            bindings.set(KeyAction::ViewWrap, own.clone()),
            Err(BindError::Collision {
                shortcut: own[0],
                context: Context::Editor,
                first: KeyAction::EditDuplicate,
            })
        );
        assert_eq!(bindings.shortcuts(KeyAction::EditDuplicate), own);
    }

    #[test]
    fn shortcut_is_read_as_the_interface_shows_it() {
        for key in KeyName::all() {
            let shortcuts = vec![
                Shortcut::new(Mods::CTRL.with(Mods::SHIFT), key),
                Shortcut::new(Mods::ALT, key),
            ];
            let shortcuts_text = format!("{}, {}", shortcuts[0], shortcuts[1]);
            assert_eq!(parse(&shortcuts_text), Ok(shortcuts), "{shortcuts_text}");
        }
        let comma = Shortcut::new(Mods::CTRL, Comma);
        assert_eq!(parse("Ctrl+,,Ctrl+D"), Ok(vec![comma, ctrl(b'D')]));
        assert_eq!(parse("Ctrl + , , Ctrl+D ,"), Ok(vec![comma, ctrl(b'D')]));
        assert_eq!(parse("Ctrl+D,"), Ok(vec![ctrl(b'D')]));
        assert_eq!(parse("Num+, Ctrl+D").unwrap().len(), 2);
    }

    #[test]
    fn find_prefers_exact_strokes_then_the_closest_held_modifiers() {
        let keymap = Bindings::default();
        let editor = [Context::Editor, Context::Global];
        assert_eq!(
            keymap.find(ctrl(b'D'), &editor),
            Some(KeyAction::EditDuplicate)
        );
        // Лишние модификаторы не мешают: Ctrl+Shift+D дублирует строку, Shift+Enter начинает новую.
        let shifted_shortcut = Shortcut::new(Mods::CTRL.with(Mods::SHIFT), Letter(b'D'));
        assert_eq!(
            keymap.find(shifted_shortcut, &editor),
            Some(KeyAction::EditDuplicate)
        );
        assert_eq!(
            keymap.find(Shortcut::new(Mods::SHIFT, Enter), &editor),
            Some(KeyAction::EditNewline)
        );
        // Точное совпадение важнее: Ctrl+Shift+Z - повтор, а не отмена.
        let redo = Shortcut::new(Mods::CTRL.with(Mods::SHIFT), Letter(b'Z'));
        assert_eq!(keymap.find(redo, &editor), Some(KeyAction::EditRedo));
        // Из нестрогих совпадений выбирается то, где совпало больше модификаторов:
        // Ctrl+Alt+Shift+Z - это повтор.
        let all = Shortcut::new(Mods(7), Letter(b'Z'));
        assert_eq!(keymap.find(all, &editor), Some(KeyAction::EditRedo));
        assert_eq!(keymap.find(ctrl(b'Q'), &editor), None);
        // Ближний контекст важнее: ↑ при открытой подсказке параметров выбирает перегрузку.
        let up_arrow = Shortcut::new(Mods::NONE, Up);
        let signature = [Context::Signature, Context::Editor, Context::Global];
        assert_eq!(
            keymap.find(up_arrow, &signature),
            Some(KeyAction::SignaturePrev)
        );
        assert_eq!(keymap.find(up_arrow, &editor), Some(KeyAction::CaretUp));
        assert!(
            keymap
                .actions_for(Shortcut::new(Mods::NONE, Enter))
                .contains(&(KeyAction::ListAccept, Context::Tree))
        );
    }

    /// Лишний модификатор: из одинаково подходящих действует сочетание ближнего контекста.
    #[test]
    fn loose_match_prefers_the_nearest_context() {
        let bindings = Bindings::default();
        let shortcut = Shortcut::new(Mods::CTRL, KeyName::Up);
        let contexts = [Context::Completion, Context::Editor, Context::Global];
        assert!((contexts.iter()).all(|&it| exact_in(&bindings.table(), shortcut, it).is_none()));
        assert_eq!(bindings.find(shortcut, &contexts), Some(KeyAction::ListUp));
    }
}
