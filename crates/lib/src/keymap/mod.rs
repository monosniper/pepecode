//! Раскладка: умолчания и переопределения пользователя, поиск действия по сочетанию,
//! столкновения и перекрытия, запись сочетаний в файл настроек; нажатие окна (`pressed`); вкладка
//! "Клавиши" экрана настроек (`tab`, её вид - `tab_view`).

mod defaults;
mod edit;
#[cfg(test)]
mod outside;
pub mod pressed;
pub mod tab;
pub mod tab_view;

pub use defaults::{
    Binding, Bindings, Bound, DEFAULTS, Refusal, act, parent, parse, strokes_in, write,
};
pub use edit::{Gesture, edit};

#[cfg(test)]
mod tests {

    use super::*;
    use pepe_ui::keys::KeyName::*;
    use pepe_ui::keys::{Act, Context, KeyName, Mods, Stroke};

    fn ctrl(letter: u8) -> Stroke {
        Stroke::new(Mods::CTRL, Letter(letter))
    }

    #[test]
    fn values_are_written_and_read_back() {
        for key in KeyName::all() {
            let strokes = vec![
                Stroke::new(Mods::CTRL.with(Mods::SUPER), key),
                Stroke::new(Mods::NONE, key),
            ];
            assert_eq!(parse(&write(&strokes)), Ok(strokes), "{key:?}");
        }
        assert_eq!(
            write(&[ctrl(b'D'), Stroke::new(Mods::ALT, Comma)]),
            "Ctrl+D, Alt+Comma"
        );
        assert_eq!(
            write(&[Stroke::new(Mods(15), F(5))]),
            "Ctrl+Alt+Shift+Super+F5"
        );
        assert_eq!(
            parse("shift+CTRL+d, alt+s"),
            Ok(vec![
                Stroke::new(Mods::CTRL.with(Mods::SHIFT), Letter(b'D')),
                Stroke::new(Mods::ALT, Letter(b'S'))
            ])
        );
        assert_eq!(parse("Ctrl+Comma, Alt+S").unwrap().len(), 2);
        assert_eq!(parse("None"), Ok(Vec::new()));
        assert_eq!(parse("Ctrl+,"), Err("Ctrl+".into()));
        assert_eq!(parse("Ctrl+Д"), Err("Ctrl+Д".into()));
        assert_eq!(parse("Hyper+D"), Err("Hyper+D".into()));
        assert_eq!(parse("Ctrl+D,"), Err(String::new()));
        assert_eq!(Stroke::new(Mods::CTRL, Comma).to_string(), "Ctrl+,");
        assert_eq!(
            Stroke::new(Mods::ALT.with(Mods::SHIFT), Left).to_string(),
            "Alt+Shift+←"
        );
        assert_eq!(Stroke::new(Mods::NONE, NumAdd).to_string(), "Num+");
    }

    #[test]
    fn find_prefers_exact_strokes_then_the_closest_held_modifiers() {
        let keymap = Bindings::default();
        let editor = [Context::Editor, Context::Global];
        assert_eq!(keymap.find(ctrl(b'D'), &editor), Some(Act::EditDuplicate));
        // Лишние модификаторы не мешают: Ctrl+Shift+D дублирует, Shift+Enter - новая строка.
        let shifted = Stroke::new(Mods::CTRL.with(Mods::SHIFT), Letter(b'D'));
        assert_eq!(keymap.find(shifted, &editor), Some(Act::EditDuplicate));
        assert_eq!(
            keymap.find(Stroke::new(Mods::SHIFT, Enter), &editor),
            Some(Act::EditNewline)
        );
        // Точное совпадение важнее: Ctrl+Shift+Z - повтор, а не отмена.
        let redo = Stroke::new(Mods::CTRL.with(Mods::SHIFT), Letter(b'Z'));
        assert_eq!(keymap.find(redo, &editor), Some(Act::EditRedo));
        // Из нестрогих - с наибольшим числом совпавших: Ctrl+Alt+Shift+Z - повтор.
        let all = Stroke::new(Mods(7), Letter(b'Z'));
        assert_eq!(keymap.find(all, &editor), Some(Act::EditRedo));
        assert_eq!(keymap.find(ctrl(b'Q'), &editor), None);
        // Ближний контекст важнее: ↑ при подсказке параметров - перегрузка.
        let up = Stroke::new(Mods::NONE, Up);
        let signature = [Context::Signature, Context::Editor, Context::Global];
        assert_eq!(keymap.find(up, &signature), Some(Act::SignaturePrev));
        assert_eq!(keymap.find(up, &editor), Some(Act::CaretUp));
        assert!(
            keymap
                .same(Stroke::new(Mods::NONE, Enter))
                .contains(&(Act::ListAccept, Context::Tree))
        );
    }
}
