//! Поле ввода в несколько рядов: правит его то же поле, что и строки ввода, а ряды, движение между
//! ними и прокрутка - здесь. Прочитанный буфер обмена получает владелец.

use pepe_lib::editor::input_field::TextInput;
use pepe_ui::{
    draw::{
        InputView,
        parts::{Painter, TextBoxLayout},
    },
    keys::KeyAction,
};

use super::field::{ACTS, Field, FieldOutcome};
use crate::{
    exec::{Component, Cx},
    system::ClipboardRead,
    widget::concat_actions,
};

const OWN_ACTIONS: &[KeyAction] = &[
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListAccept,
];
/// Действия, которые берёт поле. Enter в нём начинает новую строку.
pub const ACTIONS: &[KeyAction] =
    &concat_actions::<{ OWN_ACTIONS.len() + ACTS.len() }>(&[OWN_ACTIONS, ACTS]);

#[derive(Debug)]
pub struct TextBox {
    field: Field,
    first_row: usize,
    /// Место, к которому стремится курсор, пока идёт по рядам вверх и вниз.
    goal_x: Option<f32>,
}

impl TextBox {
    pub fn new(text: impl Into<String>) -> Self {
        TextBox {
            field: Field::new(text),
            first_row: 0,
            goal_x: None,
        }
    }

    pub fn text(&self) -> &str {
        self.field.text()
    }

    pub fn input(&self) -> InputView<'_> {
        self.field.input()
    }

    pub fn first_row(&self) -> usize {
        self.first_row
    }

    /// Заменяет весь текст; отменяется как обычная правка.
    pub fn set(&mut self, text: impl Into<String>) {
        self.field.set(text);
        self.goal_x = None;
    }

    pub fn insert(&mut self, text: &str) {
        self.field.insert_lines(text);
        self.goal_x = None;
    }

    pub fn insert_typed(&mut self, input: &TextInput) {
        self.field.insert_typed(input);
        self.goal_x = None;
    }

    /// Исполняет действие. `lay` раскладывает текст по рядам.
    pub fn act<C: Component>(
        &mut self,
        action: KeyAction,
        painter: &Painter,
        lay: impl Fn(&Painter, &str) -> TextBoxLayout,
        make_msg: impl Fn(ClipboardRead) -> C::Msg + Send + Sync + 'static,
        cx: &mut Cx<C>,
    ) -> FieldOutcome {
        let layout = lay(painter, self.text());
        let caret = self.input().caret.unwrap_or(0);
        let row = layout.row_of(caret);
        match action {
            KeyAction::ListUp | KeyAction::ListDown => {
                let next = match action {
                    KeyAction::ListUp => row.checked_sub(1),
                    _ => Some(row + 1).filter(|&next| next < layout.rows.len()),
                };
                let x = self
                    .goal_x
                    .unwrap_or_else(|| layout.caret_x(painter, caret, self.text()));
                if let Some(next) = next {
                    let caret = layout.char_in_row(painter, next, x, self.text());
                    self.field.place(caret, false);
                }
                self.goal_x = Some(x);

                return FieldOutcome::Unchanged;
            }
            KeyAction::ListAccept => {
                self.insert("\n");

                return FieldOutcome::Edited;
            }
            KeyAction::CaretLineStart | KeyAction::CaretLineStartSelect => {
                let start = layout.rows[row].start;
                self.field
                    .place(start, action == KeyAction::CaretLineStartSelect);
            }
            KeyAction::CaretLineEnd | KeyAction::CaretLineEndSelect => {
                // У перенесённого ряда последний символ - пробел: курсор остаётся в этом же ряду.
                let is_wrapped = (layout.rows.get(row + 1))
                    .is_some_and(|next| next.start == layout.rows[row].end);
                let end = layout.rows[row].end - usize::from(is_wrapped);
                self.field
                    .place(end, action == KeyAction::CaretLineEndSelect);
            }
            _ => {
                self.goal_x = None;

                return self.field.act_with_clipboard(action, make_msg, cx);
            }
        }
        self.goal_x = None;

        FieldOutcome::Unchanged
    }

    /// Прокручивает поле так, чтобы курсор был виден.
    pub fn show_caret(&mut self, layout: &TextBoxLayout) {
        let row = layout.row_of(self.input().caret.unwrap_or(0));
        let last_top = layout.rows.len().saturating_sub(layout.page());
        let first_visible = (row + 1).saturating_sub(layout.page());
        self.first_row = self.first_row.clamp(first_visible, row).min(last_top);
    }

    /// Прокручивает на `rows` рядов, не дальше краёв.
    pub fn scroll(&mut self, rows: isize, layout: &TextBoxLayout) {
        let last_top = layout.rows.len().saturating_sub(layout.page());
        self.first_row = self.first_row.saturating_add_signed(rows).min(last_top);
    }

    /// Нажатие в точке `at`, `clicks`-е подряд.
    pub fn press(
        &mut self,
        (painter, layout): (&Painter, &TextBoxLayout),
        at: (f64, f64),
        (clicks, extends_selection): (usize, bool),
    ) {
        let index = layout.char_at(painter, at, self.first_row, self.text());
        self.field.press_char(index, clicks, extends_selection);
        self.goal_x = None;
    }

    pub fn drag_selection(
        &mut self,
        (painter, layout): (&Painter, &TextBoxLayout),
        at: (f64, f64),
    ) {
        let index = layout.char_at(painter, at, self.first_row, self.text());
        self.field.place(index, true);
    }
}
