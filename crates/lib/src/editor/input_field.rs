//! Поле ввода - один элемент на все строки ввода: курсор, выделение, правка, клавиши, мышь.
//! Позиции - номера символов.

use pepe_core::is_word;
use pepe_ui::keys::{KeyAction, Mods};

use crate::search::fuzzy::byte;

/// Куда двигается курсор строки ввода.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CaretMove {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
}

/// Что клавиша сделала с полем.
#[derive(Debug, PartialEq)]
pub enum KeyOutcome {
    /// Клавиша не поля.
    NotHandled,
    /// Сдвинулись курсор или выделение.
    Moved,
    /// Изменился текст.
    Edited,
    /// Ctrl+C, Ctrl+X (`true`): выделенное - в буфер обмена.
    Copy(bool),
    /// Ctrl+V: текст из буфера обмена - на место выделения.
    Paste,
}

/// Поле ввода: текст, курсор и другой конец выделения. Позиции - номера символов.
#[derive(Debug)]
pub struct Field {
    pub text: String,
    pub caret: usize,
    pub anchor: Option<usize>,
    undo: Vec<FieldSnapshot>,
    redo: Vec<FieldSnapshot>,
    /// Серия правок, к которой присоединяется следующая такая же: её вид и курсор после неё.
    run: Option<(EditSeries, usize)>,
}

/// Состояние поля до правки или после неё: для отмены и возврата.
#[derive(Debug)]
struct FieldSnapshot {
    text: String,
    caret: usize,
    anchor: Option<usize>,
}

/// Правка, идущие подряд правки которой - одна запись отмены.
#[derive(Debug, Clone, Copy, PartialEq)]
enum EditSeries {
    Type,
    /// Стирание без выделения: влево (`true`) или вправо.
    Erase(bool),
}

impl Field {
    /// Поле с текстом `text`; курсор - в конце.
    pub fn new(text: String) -> Self {
        let caret = text.chars().count();

        Self {
            text,
            caret,
            anchor: None,
            undo: Vec::new(),
            redo: Vec::new(),
            run: None,
        }
    }

    /// Поле для отрисовки.
    pub fn input(&self) -> pepe_ui::draw::InputView<'_> {
        pepe_ui::draw::InputView {
            text: &self.text,
            caret: Some(self.caret),
            selection: self.selection(),
        }
    }

    /// Заменяет текст целиком; курсор - в конце.
    pub fn set(&mut self, text: String) {
        self.edit(None, |field| {
            field.caret = text.chars().count();
            (field.text, field.anchor) = (text, None);
        });
    }

    /// Выделение: начало и конец по порядку; `None` - ничего не выделено.
    pub fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor.filter(|&anchor| anchor != self.caret)?;

        Some((anchor.min(self.caret), anchor.max(self.caret)))
    }

    pub fn selected_text(&self) -> Option<String> {
        let (from, to) = self.selection()?;

        Some(self.text.chars().skip(from).take(to - from).collect())
    }

    /// Вставляет текст вместо выделения; курсор - после вставленного.
    pub fn insert(&mut self, text: &str) {
        self.edit(None, |field| field.replace_selection(text));
    }

    /// Стирает выделение, а без него - символ (или слово, `word`) слева (`back`) или справа.
    pub fn erase(&mut self, back: bool, word: bool) {
        self.edit(None, |field| field.delete_chars(back, word));
    }

    /// Ctrl+Z (`back`), Ctrl+Shift+Z и Ctrl+Y: текст, курсор и выделение - как до отменённой
    /// правки или после возвращённой. `false` - отменять или возвращать нечего.
    pub fn undo_or_redo(&mut self, back: bool) -> bool {
        let Some(shot) = (if back { &mut self.undo } else { &mut self.redo }).pop() else {
            return false;
        };
        let now = self.snapshot();
        (if back { &mut self.redo } else { &mut self.undo }).push(now);
        (self.text, self.caret, self.anchor) = (shot.text, shot.caret, shot.anchor);
        self.run = None;

        true
    }

    /// Правка `change` с записью для отмены; правка вида `run` без выделения, начатая там, где
    /// кончилась прошлая такая же, дописывается в её запись.
    fn edit(&mut self, run: Option<EditSeries>, change: impl FnOnce(&mut Self)) {
        let run = run.filter(|_| self.selection().is_none());
        let joins = run.is_some() && self.run == run.map(|run| (run, self.caret));
        let before = self.snapshot();
        change(self);
        if self.text == before.text {
            return;
        }
        if !joins {
            self.undo.push(before);
        }
        self.redo.clear();
        self.run = run.map(|run| (run, self.caret));
    }

    fn snapshot(&self) -> FieldSnapshot {
        FieldSnapshot {
            text: self.text.clone(),
            caret: self.caret,
            anchor: self.anchor,
        }
    }

    fn replace_selection(&mut self, text: &str) {
        self.erase_selection();
        let at = byte(&self.text, self.caret);
        self.text.insert_str(at, text);
        self.caret += text.chars().count();
    }

    fn delete_chars(&mut self, back: bool, word: bool) {
        if self.erase_selection() {
            return;
        }
        let other = match (back, word) {
            (true, false) => self.caret.saturating_sub(1),
            (true, true) => self.word(self.caret, false),
            (false, false) => (self.caret + 1).min(self.len()),
            (false, true) => self.word(self.caret, true),
        };
        let (from, to) = (other.min(self.caret), other.max(self.caret));
        self.text
            .replace_range(byte(&self.text, from)..byte(&self.text, to), "");
        self.caret = from;
    }

    /// Двигает курсор; с `select` выделение тянется за ним, без - снимается (а шаг влево или
    /// вправо при выделении встаёт на его край).
    pub fn move_caret(&mut self, step: CaretMove, select: bool) {
        if !select && let Some((from, to)) = self.selection() {
            self.anchor = None;
            match step {
                CaretMove::Left => return self.caret = from,
                CaretMove::Right => return self.caret = to,
                _ => {}
            }
        }
        if select {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = match step {
            CaretMove::Left => self.caret.saturating_sub(1),
            CaretMove::Right => (self.caret + 1).min(self.len()),
            CaretMove::WordLeft => self.word(self.caret, false),
            CaretMove::WordRight => self.word(self.caret, true),
            CaretMove::Home => 0,
            CaretMove::End => self.len(),
        };
    }

    /// Ставит курсор на символ `at`; с `select` - выделение от прежнего места.
    pub fn place(&mut self, at: usize, select: bool) {
        if select {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = at.min(self.len());
    }

    /// Нажатие мыши на символ `at`, `count`-е подряд: первое ставит курсор (с `extend` -
    /// выделение от прежнего места), второе выделяет слово, третье - всё.
    pub fn press(&mut self, at: usize, count: usize, extend: bool) {
        match count {
            0 | 1 => self.place(at, extend),
            2 => self.select_word(at),
            _ => self.select_all(),
        }
    }

    /// Берёт ли поле действие `act` с набранным `text` при зажатых `mods`: курсор, стирание,
    /// выделить всё, отмена и возврат, буфер обмена, ввод текста без Ctrl, Alt и Super.
    pub fn handles(act: Option<KeyAction>, text: Option<&str>, mods: Mods) -> bool {
        let typed = || {
            let plain = !mods.has(Mods::CTRL) && !mods.has(Mods::ALT) && !mods.has(Mods::SUPER);
            plain && text.is_some_and(|text| !text.chars().any(char::is_control))
        };
        let acts = matches!(
            act,
            Some(
                KeyAction::CaretLeft
                    | KeyAction::CaretLeftSelect
                    | KeyAction::CaretRight
                    | KeyAction::CaretRightSelect
                    | KeyAction::CaretWordLeft
                    | KeyAction::CaretWordLeftSelect
                    | KeyAction::CaretWordRight
                    | KeyAction::CaretWordRightSelect
                    | KeyAction::CaretLineStart
                    | KeyAction::CaretLineStartSelect
                    | KeyAction::CaretLineEnd
                    | KeyAction::CaretLineEndSelect
                    | KeyAction::EditBackspace
                    | KeyAction::EditDeleteWordLeft
                    | KeyAction::EditDelete
                    | KeyAction::EditDeleteWordRight
                    | KeyAction::EditSelectAll
                    | KeyAction::EditUndo
                    | KeyAction::EditRedo
                    | KeyAction::EditCopy
                    | KeyAction::EditCut
                    | KeyAction::EditPaste
            )
        );

        acts || typed()
    }

    /// Действие раскладки `act` с набранным `text` и зажатыми `mods`: курсор (по словам,
    /// выделяя), стирание (слово), выделить всё, отмена и возврат, ввод текста; копирование,
    /// вырезание и вставку решает владелец буфера обмена. Чего не берёт `handles` - `KeyOutcome::NotHandled`.
    pub fn key(&mut self, act: Option<KeyAction>, text: Option<&str>, mods: Mods) -> KeyOutcome {
        if !Self::handles(act, text, mods) {
            return KeyOutcome::NotHandled;
        }
        let step = match act {
            Some(KeyAction::CaretLeft | KeyAction::CaretLeftSelect) => Some(CaretMove::Left),
            Some(KeyAction::CaretRight | KeyAction::CaretRightSelect) => Some(CaretMove::Right),
            Some(KeyAction::CaretWordLeft | KeyAction::CaretWordLeftSelect) => {
                Some(CaretMove::WordLeft)
            }
            Some(KeyAction::CaretWordRight | KeyAction::CaretWordRightSelect) => {
                Some(CaretMove::WordRight)
            }
            Some(KeyAction::CaretLineStart | KeyAction::CaretLineStartSelect) => {
                Some(CaretMove::Home)
            }
            Some(KeyAction::CaretLineEnd | KeyAction::CaretLineEndSelect) => Some(CaretMove::End),
            _ => None,
        };
        if let Some(step) = step {
            self.move_caret(step, mods.has(Mods::SHIFT));
            return KeyOutcome::Moved;
        }
        match act {
            Some(act @ (KeyAction::EditBackspace | KeyAction::EditDeleteWordLeft)) => {
                let word = act == KeyAction::EditDeleteWordLeft;
                self.edit(Some(EditSeries::Erase(true)), |field| {
                    field.delete_chars(true, word)
                })
            }
            Some(act @ (KeyAction::EditDelete | KeyAction::EditDeleteWordRight)) => {
                let word = act == KeyAction::EditDeleteWordRight;
                self.edit(Some(EditSeries::Erase(false)), |field| {
                    field.delete_chars(false, word)
                })
            }
            Some(KeyAction::EditSelectAll) => {
                self.select_all();
                return KeyOutcome::Moved;
            }
            Some(act @ (KeyAction::EditUndo | KeyAction::EditRedo)) => {
                return match self.undo_or_redo(act == KeyAction::EditUndo) {
                    true => KeyOutcome::Edited,
                    false => KeyOutcome::Moved,
                };
            }
            Some(act @ (KeyAction::EditCopy | KeyAction::EditCut)) => {
                return KeyOutcome::Copy(act == KeyAction::EditCut);
            }
            Some(KeyAction::EditPaste) => return KeyOutcome::Paste,
            _ => {
                let text = text.unwrap_or_default();
                self.edit(Some(EditSeries::Type), |field| {
                    field.replace_selection(text)
                })
            }
        }

        KeyOutcome::Edited
    }

    pub fn select_all(&mut self) {
        (self.anchor, self.caret) = (Some(0), self.len());
    }

    /// Выделяет слово у символа `at`; не у слова - только ставит курсор.
    pub fn select_word(&mut self, at: usize) {
        let at = at.min(self.len());
        let split = byte(&self.text, at);
        let (head, tail) = self.text.split_at(split);
        let from = at - head.chars().rev().take_while(|&sign| is_word(sign)).count();
        let to = at + tail.chars().take_while(|&sign| is_word(sign)).count();
        (self.anchor, self.caret) = ((from < to).then_some(from), to);
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    /// Граница слова от символа `at`: вправо (`forward`) - за концом следующего слова, влево -
    /// у начала предыдущего.
    fn word(&self, at: usize, forward: bool) -> usize {
        let (head, tail) = self.text.split_at(byte(&self.text, at));
        match forward {
            true => at + pepe_core::word_step_len(tail.chars()),
            false => at - pepe_core::word_step_len(head.chars().rev()),
        }
    }

    /// Стирает выделенное; `false` - выделения не было.
    fn erase_selection(&mut self) -> bool {
        let Some((from, to)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        self.text
            .replace_range(byte(&self.text, from)..byte(&self.text, to), "");
        (self.caret, self.anchor) = (from, None);

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_ui::keys::Context;

    /// Нажатие `shortcut` в поле строки ввода, как его видит раскладка по умолчанию.
    fn key(field: &mut Field, shortcut: &str) -> KeyOutcome {
        let pressed = crate::keymap::key_press::press::pressed(shortcut);
        let act = (pressed.shortcut()).and_then(|recorded| {
            crate::keymap::Bindings::default().find(recorded, &[Context::Prompt])
        });
        field.key(act, pressed.text.as_deref(), pressed.mods)
    }

    #[test]
    fn step_aside_from_a_selection_lands_on_its_edge() {
        let mut field = Field::new("абвгд".into());
        field.place(1, false);
        field.place(3, true);
        field.move_caret(CaretMove::Left, false);
        assert_eq!((field.caret, field.selection()), (1, None));
        field.place(3, true);
        field.move_caret(CaretMove::Right, false);
        assert_eq!((field.caret, field.selection()), (3, None));
    }

    #[test]
    fn steps_stop_at_the_edges() {
        let mut field = Field::new("аб".into());
        field.move_caret(CaretMove::Right, false);
        assert_eq!(field.caret, 2);
        field.move_caret(CaretMove::Home, false);
        field.move_caret(CaretMove::Left, false);
        assert_eq!(field.caret, 0);
        field.move_caret(CaretMove::WordLeft, false);
        assert_eq!(field.caret, 0);
        field.move_caret(CaretMove::End, true);
        field.move_caret(CaretMove::WordRight, true);
        assert_eq!(field.selection(), Some((0, 2)));
    }

    #[test]
    fn erase_takes_the_selection_or_a_word_or_a_sign() {
        let mut field = Field::new("раз два три".into());
        field.erase(true, true);
        assert_eq!(field.text, "раз два ");
        field.erase(true, false);
        assert_eq!(field.text, "раз два");
        field.move_caret(CaretMove::Home, false);
        field.erase(false, true);
        assert_eq!(field.text, " два");
        field.select_all();
        field.erase(true, false);
        assert_eq!((field.text.as_str(), field.caret), ("", 0));
    }

    #[test]
    fn place_with_select_keeps_the_first_end() {
        let mut field = Field::new("раз два три".into());
        field.place(4, false);
        field.place(7, true);
        field.place(1, true);
        assert_eq!(field.selected_text().as_deref(), Some("аз "));
        field.place(5, false);
        assert_eq!(field.selection(), None);
    }

    #[test]
    fn select_word_takes_the_word_or_nothing() {
        let mut field = Field::new("ab_cd ef".into());
        field.select_word(2);
        assert_eq!(field.selected_text().as_deref(), Some("ab_cd"));
        field.select_word(5);
        assert_eq!(field.selected_text().as_deref(), Some("ab_cd"));
        field.select_word(8);
        assert_eq!(field.selected_text().as_deref(), Some("ef"));
        let mut field = Field::new("a - b".into());
        field.select_word(2);
        assert_eq!((field.caret, field.anchor), (2, None));
    }

    #[test]
    fn presses_place_then_take_a_word_then_everything() {
        let mut field = Field::new("раз два".into());
        field.press(5, 1, false);
        assert_eq!((field.caret, field.selection()), (5, None));
        field.press(1, 1, true);
        assert_eq!(field.selection(), Some((1, 5)));
        field.press(5, 2, false);
        assert_eq!(field.selected_text().as_deref(), Some("два"));
        field.press(5, 3, false);
        assert_eq!(field.selected_text().as_deref(), Some("раз два"));
    }

    #[test]
    fn keys_move_select_and_edit() {
        let mut field = Field::new("раз два".into());
        assert_eq!(key(&mut field, "Home"), KeyOutcome::Moved);
        assert_eq!(key(&mut field, "Ctrl+Shift+Right"), KeyOutcome::Moved);
        assert_eq!(field.selected_text().as_deref(), Some("раз"));
        assert_eq!(key(&mut field, "Delete"), KeyOutcome::Edited);
        assert_eq!(field.text, " два");
        key(&mut field, "End");
        assert_eq!(key(&mut field, "Ctrl+Backspace"), KeyOutcome::Edited);
        assert_eq!(field.text, " ");
        key(&mut field, "Shift+Left");
        assert_eq!(field.selection(), Some((0, 1)));
        assert_eq!(field.key(None, Some("ж"), Mods::NONE), KeyOutcome::Edited);
        assert_eq!((field.text.as_str(), field.caret), ("ж", 1));
        assert_eq!(key(&mut field, "Ctrl+A"), KeyOutcome::Moved);
        assert_eq!(field.selection(), Some((0, 1)));
        assert_eq!(key(&mut field, "Ctrl+C"), KeyOutcome::Copy(false));
        assert_eq!(key(&mut field, "Ctrl+X"), KeyOutcome::Copy(true));
        assert_eq!(key(&mut field, "Ctrl+V"), KeyOutcome::Paste);
        // Сочетание с Ctrl текст не набирает, Escape - не клавиша поля.
        assert_eq!(key(&mut field, "Ctrl+Q"), KeyOutcome::NotHandled);
        assert_eq!(key(&mut field, "Esc"), KeyOutcome::NotHandled);
        assert_eq!(field.text, "ж");
    }

    #[test]
    fn insert_goes_between_multibyte_signs_over_the_selection() {
        let mut field = Field::new("ёж".into());
        field.place(1, false);
        field.insert("—");
        assert_eq!((field.text.as_str(), field.caret), ("ё—ж", 2));
        field.place(0, false);
        field.place(2, true);
        field.insert("ü");
        assert_eq!((field.text.as_str(), field.caret), ("üж", 1));
    }

    fn typed(field: &mut Field, text: &str) {
        for sign in text.chars() {
            field.key(None, Some(&sign.to_string()), Mods::NONE);
        }
    }

    #[test]
    fn typing_in_a_row_is_undone_at_once_and_a_step_aside_breaks_the_run() {
        let mut field = Field::new("раз".into());
        typed(&mut field, " два");
        field.move_caret(CaretMove::Left, false);
        typed(&mut field, "!");
        assert_eq!(field.text, "раз дв!а");
        assert!(field.undo_or_redo(true));
        assert_eq!((field.text.as_str(), field.caret), ("раз два", 6));
        assert!(field.undo_or_redo(true));
        assert_eq!((field.text.as_str(), field.caret), ("раз", 3));
        assert!(!field.undo_or_redo(true));
        assert!(field.undo_or_redo(false));
        assert_eq!(field.text, "раз два");
    }

    #[test]
    fn erasing_in_a_row_is_one_record_and_the_selection_is_another() {
        let mut field = Field::new("раз два".into());
        for _ in 0..2 {
            key(&mut field, "Backspace");
        }
        field.place(0, false);
        field.place(2, true);
        key(&mut field, "Backspace");
        assert_eq!(field.text, "з д");
        field.undo_or_redo(true);
        assert_eq!(
            (field.text.as_str(), field.selection()),
            ("раз д", Some((0, 2)))
        );
        field.undo_or_redo(true);
        assert_eq!((field.text.as_str(), field.caret), ("раз два", 7));
    }

    #[test]
    fn undone_cut_brings_back_the_text_and_the_selection() {
        let mut field = Field::new("раз два".into());
        field.place(4, false);
        field.place(1, true);
        field.erase(true, false);
        assert_eq!(field.text, "рдва");
        field.undo_or_redo(true);
        assert_eq!(field.text, "раз два");
        assert_eq!((field.caret, field.anchor), (1, Some(4)));
    }

    #[test]
    fn paste_is_undone_and_redone_by_keys() {
        let mut field = Field::new("ab".into());
        typed(&mut field, "c");
        field.insert("де");
        assert_eq!(key(&mut field, "Ctrl+Z"), KeyOutcome::Edited);
        assert_eq!((field.text.as_str(), field.caret), ("abc", 3));
        assert_eq!(key(&mut field, "Ctrl+Shift+Z"), KeyOutcome::Edited);
        assert_eq!((field.text.as_str(), field.caret), ("abcде", 5));
        field.undo_or_redo(true);
        assert_eq!(key(&mut field, "Ctrl+Y"), KeyOutcome::Edited);
        assert_eq!(key(&mut field, "Ctrl+Y"), KeyOutcome::Moved);
        // Набор после вставки - своя запись; новая правка стирает возвраты.
        typed(&mut field, "ж");
        field.undo_or_redo(true);
        assert_eq!(field.text, "abcде");
        typed(&mut field, "ё");
        assert!(!field.undo_or_redo(false));
    }

    #[test]
    fn replaced_text_does_not_join_the_typing() {
        let mut field = Field::new(String::new());
        typed(&mut field, "fo");
        field.set("foo".into());
        typed(&mut field, "d");
        field.undo_or_redo(true);
        assert_eq!(field.text, "foo");
        field.undo_or_redo(true);
        assert_eq!(field.text, "fo");
    }
}
