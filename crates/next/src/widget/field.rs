//! Поле ввода: правка, выделение, отмена, буфер обмена, место под указателем. Прочитанное из
//! буфера приходит владельцу, он отдаёт его полю.

use pepe_lib::editor::input_field::{self, KeyOutcome};
use pepe_ui::{
    draw::{FieldSpot, Fonts, Input, Scale, pen::field_at},
    keys::{Act, Mods},
};

use crate::{
    exec::{Component, Cx},
    world::Pasted,
};

/// Действия раскладки, которые берёт поле.
pub const ACTS: &[Act] = &[
    Act::CaretLeft,
    Act::CaretLeftSelect,
    Act::CaretRight,
    Act::CaretRightSelect,
    Act::CaretWordLeft,
    Act::CaretWordLeftSelect,
    Act::CaretWordRight,
    Act::CaretWordRightSelect,
    Act::CaretLineStart,
    Act::CaretLineStartSelect,
    Act::CaretLineEnd,
    Act::CaretLineEndSelect,
    Act::EditBackspace,
    Act::EditDeleteWordLeft,
    Act::EditDelete,
    Act::EditDeleteWordRight,
    Act::EditSelectAll,
    Act::EditUndo,
    Act::EditRedo,
    Act::EditCopy,
    Act::EditCut,
    Act::EditPaste,
];

/// Что ввод сделал с полем.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Действие не поля.
    Passed,
    /// Текст прежний.
    Same,
    Edited,
    /// Положить `text` в буфер обмена; `cut` - положено, и выделенное стирает `cut_out`.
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

    pub fn input(&self) -> Input<'_> {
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

    pub fn act(&mut self, act: Act) -> Outcome {
        let select = matches!(
            act,
            Act::CaretLeftSelect
                | Act::CaretRightSelect
                | Act::CaretWordLeftSelect
                | Act::CaretWordRightSelect
                | Act::CaretLineStartSelect
                | Act::CaretLineEndSelect
        );
        let mods = if select { Mods::SHIFT } else { Mods::NONE };

        self.key(Some(act), None, mods)
    }

    /// Действие вместе с буфером обмена; прочитанное из него придёт владельцу сообщением `pasted`.
    pub fn serve<C: Component>(
        &mut self,
        act: Act,
        pasted: impl Fn(Pasted) -> C::Msg + Send + Sync + 'static,
        cx: &mut Cx<C>,
    ) -> Outcome {
        match self.act(act) {
            Outcome::Copy { text, cut } => {
                cx.copy(text);
                if !cut {
                    return Outcome::Same;
                }
                self.cut_out();

                Outcome::Edited
            }
            Outcome::Paste => {
                cx.paste(pasted);

                Outcome::Same
            }
            other => other,
        }
    }

    pub fn typed(&mut self, text: &str) -> Outcome {
        self.key(None, Some(text), Mods::NONE)
    }

    fn key(&mut self, act: Option<Act>, text: Option<&str>, mods: Mods) -> Outcome {
        match self.0.key(act, text, mods) {
            KeyOutcome::Passed => Outcome::Passed,
            KeyOutcome::Moved => Outcome::Same,
            KeyOutcome::Edited => Outcome::Edited,
            KeyOutcome::Copy(cut) => match self.0.selected_text() {
                Some(text) => Outcome::Copy { text, cut },
                None => Outcome::Same,
            },
            KeyOutcome::Paste => Outcome::Paste,
        }
    }

    /// Вырезанное легло в буфер обмена: выделенное стёрто.
    pub fn cut_out(&mut self) {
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
        (x, spot): (f64, FieldSpot),
        (clicks, extend): (usize, bool),
        by: (&Fonts, Scale),
    ) {
        let at = field_at(by, spot, self.input(), x);
        self.0.press(at, clicks, extend);
    }

    /// Нажатый указатель ведут над колонкой `x`: выделение тянется за ним.
    pub fn pull(&mut self, (x, spot): (f64, FieldSpot), by: (&Fonts, Scale)) {
        let at = field_at(by, spot, self.input(), x);
        self.0.place(at, true);
    }
}

#[cfg(test)]
mod tests {
    use pepe_lib::keymap::{Bindings, pressed::press::pressed};
    use pepe_ui::{
        draw::{Face, Rect},
        keys::Context,
    };

    use super::*;

    const SPOT: FieldSpot = FieldSpot {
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

    /// Нажатие `stroke` в строке ввода: действие по раскладке, иначе набранное.
    fn key(field: &mut Field, stroke: &str) -> Outcome {
        let pressed = pressed(stroke);
        let act = (pressed.stroke())
            .and_then(|stroke| Bindings::default().find(stroke, &[Context::Prompt]));

        field.act(act.unwrap())
    }

    #[test]
    fn every_listed_act_is_taken_and_no_other() {
        for &act in Act::ALL {
            let taken = Field::new("раз два").act(act) != Outcome::Passed;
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
        assert_eq!(field.typed("й"), Outcome::Edited);
        assert_eq!(field.text(), "раз двй");
    }

    #[test]
    fn clipboard_goes_through_the_owner() {
        let mut field = Field::new("раз два");
        assert_eq!(field.act(Act::EditCopy), Outcome::Same, "не выделено");
        field.select(0, 3);
        let copy = |cut| Outcome::Copy {
            text: "раз".into(),
            cut,
        };
        assert_eq!(field.act(Act::EditCopy), copy(false));
        assert_eq!(field.act(Act::EditCut), copy(true));
        assert_eq!(field.text(), "раз два", "не записано - не стёрто");
        field.cut_out();
        assert_eq!(field.text(), " два");
        // Пока писали в буфер, выделение сняли: стирать нечего.
        key(&mut field, "End");
        field.cut_out();
        assert_eq!(field.text(), " два");
        key(&mut field, "Home");
        assert_eq!(field.act(Act::EditPaste), Outcome::Paste);
        field.paste("  пять \nшесть\n");
        assert_eq!(field.text(), "пять два");
        assert_eq!(field.act(Act::EditUndo), Outcome::Edited);
        assert_eq!(field.text(), " два");
        field.act(Act::EditUndo);
        assert_eq!(field.text(), "раз два");
        assert_eq!(field.act(Act::EditUndo), Outcome::Same);
    }

    #[test]
    fn pointer_places_selects_and_drags() {
        let (fonts, scale) = (Fonts::new(), Scale::USUAL);
        let by = (&fonts, scale);
        let cell = f64::from(fonts.width(Face::Mono, "0", scale));
        let at = |sign: f64| (20.0 + sign * cell, SPOT);
        let mut field = Field::new("раз два");
        field.press(at(2.2), (1, false), by);
        assert_eq!(field.input().caret, Some(2));
        field.pull(at(5.8), by);
        assert_eq!(field.input().selection, Some((2, 6)));
        field.pull((-500.0, SPOT), by);
        assert_eq!(field.input().selection, Some((0, 2)), "за краем поля");
        field.press(at(5.0), (1, true), by);
        assert_eq!(field.input().selection, Some((2, 5)), "с Shift");
        field.press(at(5.0), (2, false), by);
        assert_eq!(field.input().selection, Some((4, 7)));
        field.press(at(5.0), (3, false), by);
        assert_eq!(field.input().selection, Some((0, 7)));
    }
}
