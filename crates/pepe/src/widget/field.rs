//! Поле ввода: правка, выделение, отмена, буфер обмена и указатель. Прочитанный буфер обмена
//! получает владелец поля и передаёт его полю.

use pepe_lib::editor::input_field::{self, Erased, KeyOutcome, TextInput};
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

#[derive(Clone, Debug, PartialEq)]
pub enum FieldOutcome {
    /// Поле такого действия не берёт.
    NotHandled,
    /// Действие исполнено, но текст не изменился.
    Unchanged,
    Edited,
    /// Владелец должен положить `text` в буфер обмена. Если `is_cut`, после этого он стирает
    /// выделенное через `delete_cut_text`.
    Copy {
        text: String,
        is_cut: bool,
    },
    /// Владелец должен прочитать буфер обмена и передать текст в `paste`.
    Paste,
}

#[derive(Debug)]
pub struct Field(input_field::Field);

impl Field {
    /// Поле с текстом `text`, курсор в конце.
    pub fn new(text: impl Into<String>) -> Self {
        Field(input_field::Field::new(text.into()))
    }

    /// Поле с выделенным целиком текстом `text`: набор его заменяет.
    pub fn new_selected(text: impl Into<String>) -> Self {
        let mut field = Field::new(text);
        field.0.select_all();

        field
    }

    pub fn text(&self) -> &str {
        &self.0.text
    }

    pub fn input(&self) -> InputView<'_> {
        self.0.input()
    }

    /// Заменяет весь текст, курсор ставит в конец. Отменяется как обычная правка.
    pub fn set(&mut self, text: impl Into<String>) {
        self.0.set(text.into());
    }

    /// Вставляет текст вместе с переводами строк.
    pub fn insert_lines(&mut self, text: &str) {
        self.0.insert(text);
    }

    /// Ставит курсор перед символом `index`; с `extends_selection` выделяет от прежнего места.
    pub fn place(&mut self, index: usize, extends_selection: bool) {
        self.0.place(index, extends_selection);
    }

    /// То же, что `press`, но место уже известно.
    pub fn press_char(&mut self, index: usize, clicks: usize, extends_selection: bool) {
        self.0.press(index, clicks, extends_selection);
    }

    /// Выделяет символы от `start` до `end`, курсор ставит в `end`.
    pub fn select(&mut self, start: usize, end: usize) {
        self.0.place(start, false);
        self.0.place(end, true);
    }

    pub fn act(&mut self, action: KeyAction) -> FieldOutcome {
        let is_selecting = matches!(
            action,
            KeyAction::CaretLeftSelect
                | KeyAction::CaretRightSelect
                | KeyAction::CaretWordLeftSelect
                | KeyAction::CaretWordRightSelect
                | KeyAction::CaretLineStartSelect
                | KeyAction::CaretLineEndSelect
        );
        let mods = if is_selecting {
            Mods::SHIFT
        } else {
            Mods::NONE
        };

        self.key(Some(action), None, mods)
    }

    /// Исполняет действие и сам работает с буфером обмена. Прочитанное из буфера придёт владельцу
    /// сообщением `make_msg`.
    pub fn act_with_clipboard<C: Component>(
        &mut self,
        action: KeyAction,
        make_msg: impl Fn(ClipboardRead) -> C::Msg + Send + Sync + 'static,
        cx: &mut Cx<C>,
    ) -> FieldOutcome {
        match self.act(action) {
            FieldOutcome::Copy { text, is_cut } => {
                cx.copy(text);
                if !is_cut {
                    return FieldOutcome::Unchanged;
                }
                self.delete_cut_text();

                FieldOutcome::Edited
            }
            FieldOutcome::Paste => {
                cx.paste(make_msg);

                FieldOutcome::Unchanged
            }
            other => other,
        }
    }

    /// Берёт набранный текст. Подтверждённый в IME отменяется отдельно от набранного до него, а
    /// неподтверждённый только показан.
    pub fn insert_typed(&mut self, input: &TextInput) -> FieldOutcome {
        match input {
            TextInput::Typed(text) => self.key(None, Some(text), Mods::NONE),
            TextInput::Preedit(preedit) => {
                self.0.compose(preedit);

                FieldOutcome::Unchanged
            }
            TextInput::Composed(text) => {
                self.0.insert(text);

                FieldOutcome::Edited
            }
        }
    }

    fn key(&mut self, action: Option<KeyAction>, text: Option<&str>, mods: Mods) -> FieldOutcome {
        match self.0.key(action, text, mods) {
            KeyOutcome::NotHandled => FieldOutcome::NotHandled,
            KeyOutcome::Moved => FieldOutcome::Unchanged,
            KeyOutcome::Edited => FieldOutcome::Edited,
            KeyOutcome::Copy(is_cut) => match self.0.selected_text() {
                Some(text) => FieldOutcome::Copy { text, is_cut },
                None => FieldOutcome::Unchanged,
            },
            KeyOutcome::Paste => FieldOutcome::Paste,
        }
    }

    /// Стирает выделенное, когда вырезанный текст уже в буфере обмена.
    pub fn delete_cut_text(&mut self) {
        if self.0.selection().is_some() {
            self.0.erase(Erased::CharLeft);
        }
    }

    /// Вставляет текст из буфера обмена: только первую строку, без пробелов по краям.
    pub fn paste(&mut self, text: &str) {
        self.0
            .insert(text.lines().next().unwrap_or_default().trim());
    }

    /// Нажатие указателем на горизонтали `x` поля, `clicks`-е подряд. Первое ставит курсор или, с
    /// `extends_selection`, выделяет от прежнего места, второе выделяет слово, третье - весь текст.
    pub fn press(
        &mut self,
        (x, field_layout): (f64, FieldLayout),
        (clicks, extends_selection): (usize, bool),
        fonts_and_scale: (&Fonts, Scale),
    ) {
        let char_index = char_at_x(fonts_and_scale, field_layout, self.input(), x);
        self.0.press(char_index, clicks, extends_selection);
    }

    /// Нажатый указатель сдвинули на горизонталь `x`: выделение тянется за ним.
    pub fn drag_selection(
        &mut self,
        (x, field_layout): (f64, FieldLayout),
        fonts_and_scale: (&Fonts, Scale),
    ) {
        let char_index = char_at_x(fonts_and_scale, field_layout, self.input(), x);
        self.0.place(char_index, true);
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

    /// Исполняет действие, которое сочетание `shortcut` значит в строке ввода.
    fn key(field: &mut Field, shortcut: &str) -> FieldOutcome {
        let key_press = pressed(shortcut);
        let action = (key_press.shortcut())
            .and_then(|shortcut| Bindings::default().find(shortcut, &[Context::Prompt]));

        field.act(action.unwrap())
    }

    #[test]
    fn every_listed_act_is_taken_and_no_other() {
        for &action in KeyAction::ALL {
            let is_taken = Field::new("раз два").act(action) != FieldOutcome::NotHandled;
            assert_eq!(is_taken, ACTS.contains(&action), "{action:?}");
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
        assert_eq!(
            field.insert_typed(&TextInput::Typed("й".into())),
            FieldOutcome::Edited
        );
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
        let copy = |is_cut| FieldOutcome::Copy {
            text: "раз".into(),
            is_cut,
        };
        assert_eq!(field.act(KeyAction::EditCopy), copy(false));
        assert_eq!(field.act(KeyAction::EditCut), copy(true));
        assert_eq!(field.text(), "раз два", "не записано - не стёрто");
        field.delete_cut_text();
        assert_eq!(field.text(), " два");
        // Пока текст записывался в буфер, выделение сняли: стирать нечего.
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
        let fonts_and_scale = (&fonts, scale);
        let char_width = f64::from(fonts.width(Face::Mono, "0", scale));
        let point_at = |column: f64| (20.0 + column * char_width, FIELD_LAYOUT);
        let mut field = Field::new("раз два");
        field.press(point_at(2.2), (1, false), fonts_and_scale);
        assert_eq!(field.input().caret, Some(2));
        field.drag_selection(point_at(5.8), fonts_and_scale);
        assert_eq!(field.input().selection, Some((2, 6)));
        field.drag_selection((-500.0, FIELD_LAYOUT), fonts_and_scale);
        assert_eq!(field.input().selection, Some((0, 2)), "за краем поля");
        field.press(point_at(5.0), (1, true), fonts_and_scale);
        assert_eq!(field.input().selection, Some((2, 5)), "с Shift");
        field.press(point_at(5.0), (2, false), fonts_and_scale);
        assert_eq!(field.input().selection, Some((4, 7)));
        field.press(point_at(5.0), (3, false), fonts_and_scale);
        assert_eq!(field.input().selection, Some((0, 7)));
    }
}
