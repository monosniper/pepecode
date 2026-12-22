//! Поле ввода: правка, выделение, отмена, буфер обмена, место под указателем. Прочитанное из
//! буфера приходит владельцу, он отдаёт его полю.

use pepe_lib::editor::input_field::{self, KeyOutcome};
use pepe_ui::{
    draw::{FieldLayout, Fonts, InputView, Scale, parts::char_at_x},
    keys::{KeyAction, Mods},
};

use crate::{
    exec::{Component, Cx},
    system::ClipboardRead,
};

/// Действия раскладки, которые берёт поле.
pub const ACTS: &[KeyAction] = &[
    KeyAction::CaretLeft,
    KeyAction::CaretLeftSelect,
    KeyAction::CaretRight,
    KeyAction::CaretRightSelect,
    KeyAction::CaretWordLeft,
    KeyAction::CaretWordLeftSelect,
    KeyAction::CaretWordRight,
    KeyAction::CaretWordRightSelect,
    KeyAction::CaretLineStart,
    KeyAction::CaretLineStartSelect,
    KeyAction::CaretLineEnd,
    KeyAction::CaretLineEndSelect,
    KeyAction::EditBackspace,
    KeyAction::EditDeleteWordLeft,
    KeyAction::EditDelete,
    KeyAction::EditDeleteWordRight,
    KeyAction::EditSelectAll,
    KeyAction::EditUndo,
    KeyAction::EditRedo,
    KeyAction::EditCopy,
    KeyAction::EditCut,
    KeyAction::EditPaste,
];

/// Что ввод сделал с полем.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldOutcome {
    /// Действие не поля.
    NotHandled,
    /// Текст прежний.
    Unchanged,
    Edited,
    /// Положить `text` в буфер обмена; `cut` - положено, и выделенное стирает `delete_cut_text`.
    Copy {
        text: String,
        cut: bool,
    },
    /// Прочитать буфер обмена и отдать `paste`.
    Paste,
}

#[derive(Debug)]
pub struct Field(input_field::Field);

impl Field {
    /// Поле с текстом `text`, курсор в конце.
    pub fn new(text: impl Into<String>) -> Self {
        Field(input_field::Field::new(text.into()))
    }

    pub fn text(&self) -> &str {
        &self.0.text
    }

    pub fn input(&self) -> InputView<'_> {
        self.0.input()
    }

    /// Текст вместо прежнего, курсор в конце; отменяется как правка.
    pub fn set(&mut self, text: impl Into<String>) {
        self.0.set(text.into());
    }

    /// Выделены символы от `from` до `to`, курсор в `to`.
    pub fn select(&mut self, from: usize, to: usize) {
        self.0.place(from, false);
        self.0.place(to, true);
    }

    pub fn act(&mut self, act: KeyAction) -> FieldOutcome {
        let select = matches!(
            act,
            KeyAction::CaretLeftSelect
                | KeyAction::CaretRightSelect
                | KeyAction::CaretWordLeftSelect
                | KeyAction::CaretWordRightSelect
                | KeyAction::CaretLineStartSelect
                | KeyAction::CaretLineEndSelect
        );
        let mods = if select { Mods::SHIFT } else { Mods::NONE };

        self.key(Some(act), None, mods)
    }

    /// Действие вместе с буфером обмена; прочитанное из него придёт владельцу сообщением `pasted`.
    pub fn act_with_clipboard<C: Component>(
        &mut self,
        act: KeyAction,
        pasted: impl Fn(ClipboardRead) -> C::Msg + Send + Sync + 'static,
        cx: &mut Cx<C>,
    ) -> FieldOutcome {
        match self.act(act) {
            FieldOutcome::Copy { text, cut } => {
                cx.copy(text);
                if !cut {
                    return FieldOutcome::Unchanged;
                }
                self.delete_cut_text();

                FieldOutcome::Edited
            }
            FieldOutcome::Paste => {
                cx.paste(pasted);

                FieldOutcome::Unchanged
            }
            other => other,
        }
    }

    pub fn insert_typed(&mut self, text: &str) -> FieldOutcome {
        self.key(None, Some(text), Mods::NONE)
    }

    fn key(&mut self, act: Option<KeyAction>, text: Option<&str>, mods: Mods) -> FieldOutcome {
        match self.0.key(act, text, mods) {
            KeyOutcome::NotHandled => FieldOutcome::NotHandled,
            KeyOutcome::Moved => FieldOutcome::Unchanged,
            KeyOutcome::Edited => FieldOutcome::Edited,
            KeyOutcome::Copy(cut) => match self.0.selected_text() {
                Some(text) => FieldOutcome::Copy { text, cut },
                None => FieldOutcome::Unchanged,
            },
            KeyOutcome::Paste => FieldOutcome::Paste,
        }
    }

    /// Вырезанное легло в буфер обмена: выделенное стёрто.
    pub fn delete_cut_text(&mut self) {
        if self.0.selection().is_some() {
            self.0.erase(true, false);
        }
    }

    /// Прочитанное из буфера обмена: встаёт первая строка без пробелов по краям.
    pub fn paste(&mut self, text: &str) {
        self.0
            .insert(text.lines().next().unwrap_or_default().trim());
    }

    /// Нажатие в колонке `x` поля на месте `spot`, `clicks`-е подряд: курсор (с `extend` -
    /// выделение от прежнего места), слово, всё.
    pub fn press(
        &mut self,
        (x, spot): (f64, FieldLayout),
        (clicks, extend): (usize, bool),
        by: (&Fonts, Scale),
    ) {
        let at = char_at_x(by, spot, self.input(), x);
        self.0.press(at, clicks, extend);
    }

    /// Нажатый указатель тянут над колонкой `x`: выделение тянется за ним.
    pub fn drag_selection(&mut self, (x, spot): (f64, FieldLayout), by: (&Fonts, Scale)) {
        let at = char_at_x(by, spot, self.input(), x);
        self.0.place(at, true);
    }
}

#[cfg(test)]
mod tests {
    use pepe_lib::keymap::{Bindings, key_press::press::pressed};
    use pepe_ui::{
        draw::{Face, Rect},
        keys::Context,
    };

    use super::*;

    const FIELD_LAYOUT: FieldLayout = FieldLayout {
        rect: Rect {
            left: 10.0,
            top: 0,
            width: 220.0,
            height: 28,
        },
        text: (20.0, 200.0),
        face: Face::Mono,
        frame: None,
    };

    /// Нажатие `shortcut` в строке ввода: действие по раскладке, иначе набранное.
    fn key(field: &mut Field, shortcut: &str) -> FieldOutcome {
        let pressed = pressed(shortcut);
        let act = (pressed.shortcut())
            .and_then(|recorded| Bindings::default().find(recorded, &[Context::Prompt]));

        field.act(act.unwrap())
    }

    #[test]
    fn every_listed_act_is_taken_and_no_other() {
        for &act in KeyAction::ALL {
            let taken = Field::new("раз два").act(act) != FieldOutcome::NotHandled;
            assert_eq!(taken, ACTS.contains(&act), "{act:?}");
        }
    }

    #[test]
    fn strokes_with_shift_select_and_without_it_move() {
        let mut field = Field::new("раз два");
        key(&mut field, "Ctrl+Shift+Left");
        assert_eq!(field.input().selection, Some((4, 7)));
        key(&mut field, "Shift+Home");
        assert_eq!(field.input().selection, Some((0, 7)));
        key(&mut field, "Right");
        assert_eq!(
            (field.input().caret, field.input().selection),
            (Some(7), None)
        );
        key(&mut field, "Shift+Left");
        assert_eq!(field.insert_typed("й"), FieldOutcome::Edited);
        assert_eq!(field.text(), "раз двй");
    }

    #[test]
    fn clipboard_goes_through_the_owner() {
        let mut field = Field::new("раз два");
        assert_eq!(
            field.act(KeyAction::EditCopy),
            FieldOutcome::Unchanged,
            "не выделено"
        );
        field.select(0, 3);
        let copy = |cut| FieldOutcome::Copy {
            text: "раз".into(),
            cut,
        };
        assert_eq!(field.act(KeyAction::EditCopy), copy(false));
        assert_eq!(field.act(KeyAction::EditCut), copy(true));
        assert_eq!(field.text(), "раз два", "не записано - не стёрто");
        field.delete_cut_text();
        assert_eq!(field.text(), " два");
        // Пока писали в буфер, выделение сняли: стирать нечего.
        key(&mut field, "End");
        field.delete_cut_text();
        assert_eq!(field.text(), " два");
        key(&mut field, "Home");
        assert_eq!(field.act(KeyAction::EditPaste), FieldOutcome::Paste);
        field.paste("  пять \nшесть\n");
        assert_eq!(field.text(), "пять два");
        assert_eq!(field.act(KeyAction::EditUndo), FieldOutcome::Edited);
        assert_eq!(field.text(), " два");
        field.act(KeyAction::EditUndo);
        assert_eq!(field.text(), "раз два");
        assert_eq!(field.act(KeyAction::EditUndo), FieldOutcome::Unchanged);
    }

    #[test]
    fn pointer_places_selects_and_drags() {
        let (fonts, scale) = (Fonts::new(), Scale::DEFAULT);
        let by = (&fonts, scale);
        let cell = f64::from(fonts.width(Face::Mono, "0", scale));
        let at = |sign: f64| (20.0 + sign * cell, FIELD_LAYOUT);
        let mut field = Field::new("раз два");
        field.press(at(2.2), (1, false), by);
        assert_eq!(field.input().caret, Some(2));
        field.drag_selection(at(5.8), by);
        assert_eq!(field.input().selection, Some((2, 6)));
        field.drag_selection((-500.0, FIELD_LAYOUT), by);
        assert_eq!(field.input().selection, Some((0, 2)), "за краем поля");
        field.press(at(5.0), (1, true), by);
        assert_eq!(field.input().selection, Some((2, 5)), "с Shift");
        field.press(at(5.0), (2, false), by);
        assert_eq!(field.input().selection, Some((4, 7)));
        field.press(at(5.0), (3, false), by);
        assert_eq!(field.input().selection, Some((0, 7)));
    }
}
