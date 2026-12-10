//! Поле ввода - один элемент на все строки ввода: курсор, выделение, правка, клавиши, мышь.
//! Позиции - номера символов.

use pepe_core::is_word;

use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::{paint::Target, search::fuzzy::byte};

/// Куда двигается курсор строки ввода.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum CursorMove {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
}

/// Что клавиша сделала с полем.
#[derive(Debug, PartialEq)]
pub(crate) enum KeyOutcome {
    /// Клавиша не поля.
    Passed,
    /// Сдвинулись курсор или выделение.
    Moved,
    /// Изменился текст.
    Edited,
    /// Ctrl+C, Ctrl+X (`true`): выделенное - в буфер обмена.
    Copy(bool),
    /// Ctrl+V: текст из буфера обмена - на место выделения.
    Paste,
}

impl crate::app::App {
    /// Символ открытой строки ввода в поле `id` у указателя: по месту поля в карте кадра,
    /// за краями поля - ближайший.
    fn field_point(&mut self, id: usize) -> Option<usize> {
        let spot = self.painter.field_spot(id)?;
        let scale = self.pane_frame()?.1;
        let input = self.find.prompt()?.field(id).input();
        let point = (self.mouse.window().x, self.mouse.window().y);

        self.painter.field_hit(scale, spot, input, point)
    }

    /// Нажатие в поле ввода: курсор под указатель (с Shift - выделение до него), второе
    /// нажатие подряд выделяет слово, третье - всё. `true` - нажатие досталось полю.
    pub(crate) fn input_click(&mut self) -> bool {
        let Target::Field(id) = self.mouse.hovered_target() else {
            return false;
        };
        let Some(at) = self.field_point(id) else {
            return false;
        };
        let count = self.mouse.input_press(id, at);
        let extend = self.mouse.modifiers().shift_key();
        if let Some(prompt) = self.find.prompt_mut() {
            prompt.field_mut(id).press(at, count, extend);
            prompt.on_replace = id == 1 && prompt.replace.is_some();
        }
        // Клавиши - у поля, а не у текста редактора или предпросмотра.
        self.find.unfocus_peek();
        self.find_keys(false);
        self.redraw();

        true
    }

    /// Указатель двинулся при зажатой кнопке в поле ввода: выделение тянется за ним.
    pub(crate) fn input_pull(&mut self) {
        let Some(id) = self.mouse.input_drag() else {
            return;
        };
        if let Some(at) = self.field_point(id)
            && let Some(prompt) = self.find.prompt_mut()
        {
            prompt.field_mut(id).place(at, true);
            self.redraw();
        }
    }
}

/// Поле ввода: текст, курсор и другой конец выделения. Позиции - номера символов.
pub(crate) struct Field {
    pub(crate) text: String,
    pub(crate) caret: usize,
    pub(crate) anchor: Option<usize>,
    undo: Vec<FieldSnapshot>,
    redo: Vec<FieldSnapshot>,
    /// Серия правок, к которой присоединяется следующая такая же: её вид и курсор после неё.
    run: Option<(Run, usize)>,
}

/// Состояние поля до правки или после неё: для отмены и возврата.
struct FieldSnapshot {
    text: String,
    caret: usize,
    anchor: Option<usize>,
}

/// Правка, идущие подряд правки которой - одна запись отмены.
#[derive(Clone, Copy, PartialEq)]
enum Run {
    Type,
    /// Стирание без выделения: влево (`true`) или вправо.
    Erase(bool),
}

impl Field {
    /// Поле с текстом `text`; курсор - в конце.
    pub(crate) fn new(text: String) -> Self {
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
    pub(crate) fn input(&self) -> crate::paint::Input<'_> {
        crate::paint::Input {
            text: &self.text,
            caret: Some(self.caret),
            selection: self.selection(),
        }
    }

    /// Заменяет текст целиком; курсор - в конце.
    pub(crate) fn set(&mut self, text: String) {
        self.edit(None, |field| {
            field.caret = text.chars().count();
            (field.text, field.anchor) = (text, None);
        });
    }

    /// Выделение: начало и конец по порядку; `None` - ничего не выделено.
    pub(crate) fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor.filter(|&anchor| anchor != self.caret)?;

        Some((anchor.min(self.caret), anchor.max(self.caret)))
    }

    pub(crate) fn selected_text(&self) -> Option<String> {
        let (from, to) = self.selection()?;

        Some(self.text.chars().skip(from).take(to - from).collect())
    }

    /// Вставляет текст вместо выделения; курсор - после вставленного.
    pub(crate) fn insert(&mut self, text: &str) {
        self.edit(None, |field| field.put(text));
    }

    /// Стирает выделение, а без него - символ (или слово, `word`) слева (`back`) или справа.
    pub(crate) fn erase(&mut self, back: bool, word: bool) {
        self.edit(None, |field| field.delete_chars(back, word));
    }

    /// Ctrl+Z (`back`), Ctrl+Shift+Z и Ctrl+Y: текст, курсор и выделение - как до отменённой
    /// правки или после возвращённой. `false` - отменять или возвращать нечего.
    pub(crate) fn undo_or_redo(&mut self, back: bool) -> bool {
        let Some(shot) = (if back { &mut self.undo } else { &mut self.redo }).pop() else {
            return false;
        };
        let now = self.shot();
        (if back { &mut self.redo } else { &mut self.undo }).push(now);
        (self.text, self.caret, self.anchor) = (shot.text, shot.caret, shot.anchor);
        self.run = None;

        true
    }

    /// Правка `change` с записью для отмены; правка вида `run` без выделения, начатая там, где
    /// кончилась прошлая такая же, дописывается в её запись.
    fn edit(&mut self, run: Option<Run>, change: impl FnOnce(&mut Self)) {
        let run = run.filter(|_| self.selection().is_none());
        let joins = run.is_some() && self.run == run.map(|run| (run, self.caret));
        let before = self.shot();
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

    fn shot(&self) -> FieldSnapshot {
        FieldSnapshot {
            text: self.text.clone(),
            caret: self.caret,
            anchor: self.anchor,
        }
    }

    fn put(&mut self, text: &str) {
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
    pub(crate) fn go(&mut self, step: CursorMove, select: bool) {
        if !select && let Some((from, to)) = self.selection() {
            self.anchor = None;
            match step {
                CursorMove::Left => return self.caret = from,
                CursorMove::Right => return self.caret = to,
                _ => {}
            }
        }
        if select {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = match step {
            CursorMove::Left => self.caret.saturating_sub(1),
            CursorMove::Right => (self.caret + 1).min(self.len()),
            CursorMove::WordLeft => self.word(self.caret, false),
            CursorMove::WordRight => self.word(self.caret, true),
            CursorMove::Home => 0,
            CursorMove::End => self.len(),
        };
    }

    /// Ставит курсор на символ `at`; с `select` - выделение от прежнего места.
    pub(crate) fn place(&mut self, at: usize, select: bool) {
        if select {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = at.min(self.len());
    }

    /// Нажатие мыши на символ `at`, `count`-е подряд: первое ставит курсор (с `extend` -
    /// выделение от прежнего места), второе выделяет слово, третье - всё.
    pub(crate) fn press(&mut self, at: usize, count: usize, extend: bool) {
        match count {
            0 | 1 => self.place(at, extend),
            2 => self.select_word(at),
            _ => self.select_all(),
        }
    }

    /// Клавиша `key` с набранным `text`, буквой сочетания `letter` и зажатыми `modifiers`:
    /// стрелки, Home и End (с Ctrl - по словам, с Shift - выделяя), Backspace и Delete (с
    /// Ctrl - слово), Ctrl+A, Ctrl+Z, Ctrl+Shift+Z и Ctrl+Y, ввод текста; Ctrl+C, Ctrl+X,
    /// Ctrl+V - решает владелец буфера обмена.
    pub(crate) fn key(
        &mut self,
        key: &Key,
        text: Option<&str>,
        letter: Option<char>,
        modifiers: ModifiersState,
    ) -> KeyOutcome {
        let ctrl = modifiers.control_key();
        let step = match key {
            Key::Named(NamedKey::ArrowLeft) if ctrl => Some(CursorMove::WordLeft),
            Key::Named(NamedKey::ArrowLeft) => Some(CursorMove::Left),
            Key::Named(NamedKey::ArrowRight) if ctrl => Some(CursorMove::WordRight),
            Key::Named(NamedKey::ArrowRight) => Some(CursorMove::Right),
            Key::Named(NamedKey::Home) => Some(CursorMove::Home),
            Key::Named(NamedKey::End) => Some(CursorMove::End),
            _ => None,
        };
        if let Some(step) = step {
            self.go(step, modifiers.shift_key());
            return KeyOutcome::Moved;
        }
        match (key, text) {
            (Key::Named(NamedKey::Backspace), _) => self.edit(Some(Run::Erase(true)), |field| {
                field.delete_chars(true, ctrl)
            }),
            (Key::Named(NamedKey::Delete), _) => self.edit(Some(Run::Erase(false)), |field| {
                field.delete_chars(false, ctrl)
            }),
            _ if ctrl => {
                return match letter {
                    Some('a') => {
                        self.select_all();
                        KeyOutcome::Moved
                    }
                    Some(letter @ ('z' | 'y')) => {
                        match self.undo_or_redo(letter == 'z' && !modifiers.shift_key()) {
                            true => KeyOutcome::Edited,
                            false => KeyOutcome::Moved,
                        }
                    }
                    Some(letter @ ('c' | 'x')) => KeyOutcome::Copy(letter == 'x'),
                    Some('v') => KeyOutcome::Paste,
                    _ => KeyOutcome::Passed,
                };
            }
            (_, Some(text))
                if !modifiers.alt_key()
                    && !modifiers.super_key()
                    && !text.chars().any(char::is_control) =>
            {
                self.edit(Some(Run::Type), |field| field.put(text))
            }
            _ => return KeyOutcome::Passed,
        }

        KeyOutcome::Edited
    }

    pub(crate) fn select_all(&mut self) {
        (self.anchor, self.caret) = (Some(0), self.len());
    }

    /// Выделяет слово у символа `at`; не у слова - только ставит курсор.
    pub(crate) fn select_word(&mut self, at: usize) {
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
            true => at + pepe_core::word(tail.chars()),
            false => at - pepe_core::word(head.chars().rev()),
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

    #[test]
    fn step_aside_from_a_selection_lands_on_its_edge() {
        let mut field = Field::new("абвгд".into());
        field.place(1, false);
        field.place(3, true);
        field.go(CursorMove::Left, false);
        assert_eq!((field.caret, field.selection()), (1, None));
        field.place(3, true);
        field.go(CursorMove::Right, false);
        assert_eq!((field.caret, field.selection()), (3, None));
    }

    #[test]
    fn steps_stop_at_the_edges() {
        let mut field = Field::new("аб".into());
        field.go(CursorMove::Right, false);
        assert_eq!(field.caret, 2);
        field.go(CursorMove::Home, false);
        field.go(CursorMove::Left, false);
        assert_eq!(field.caret, 0);
        field.go(CursorMove::WordLeft, false);
        assert_eq!(field.caret, 0);
        field.go(CursorMove::End, true);
        field.go(CursorMove::WordRight, true);
        assert_eq!(field.selection(), Some((0, 2)));
    }

    #[test]
    fn erase_takes_the_selection_or_a_word_or_a_sign() {
        let mut field = Field::new("раз два три".into());
        field.erase(true, true);
        assert_eq!(field.text, "раз два ");
        field.erase(true, false);
        assert_eq!(field.text, "раз два");
        field.go(CursorMove::Home, false);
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
        let none = ModifiersState::empty();
        let (ctrl, shift) = (ModifiersState::CONTROL, ModifiersState::SHIFT);
        let named = Key::Named;
        let mut field = Field::new("раз два".into());
        let key = |field: &mut Field, key: Key, modifiers| field.key(&key, None, None, modifiers);
        assert_eq!(
            key(&mut field, named(NamedKey::Home), none),
            KeyOutcome::Moved
        );
        assert_eq!(
            key(&mut field, named(NamedKey::ArrowRight), ctrl | shift),
            KeyOutcome::Moved
        );
        assert_eq!(field.selected_text().as_deref(), Some("раз"));
        assert_eq!(
            key(&mut field, named(NamedKey::Delete), none),
            KeyOutcome::Edited
        );
        assert_eq!(field.text, " два");
        key(&mut field, named(NamedKey::End), none);
        assert_eq!(
            key(&mut field, named(NamedKey::Backspace), ctrl),
            KeyOutcome::Edited
        );
        assert_eq!(field.text, " ");
        key(&mut field, named(NamedKey::ArrowLeft), shift);
        assert_eq!(field.selection(), Some((0, 1)));
        assert_eq!(
            field.key(&Key::Character("ж".into()), Some("ж"), None, none),
            KeyOutcome::Edited
        );
        assert_eq!((field.text.as_str(), field.caret), ("ж", 1));
        let letter = |field: &mut Field, letter: char| {
            field.key(
                &Key::Character(letter.to_string().into()),
                None,
                Some(letter),
                ctrl,
            )
        };
        assert_eq!(letter(&mut field, 'a'), KeyOutcome::Moved);
        assert_eq!(field.selection(), Some((0, 1)));
        assert_eq!(letter(&mut field, 'c'), KeyOutcome::Copy(false));
        assert_eq!(letter(&mut field, 'x'), KeyOutcome::Copy(true));
        assert_eq!(letter(&mut field, 'v'), KeyOutcome::Paste);
        assert_eq!(letter(&mut field, 'q'), KeyOutcome::Passed);
        // Сочетание с Ctrl текст не набирает, Escape - не клавиша поля.
        assert_eq!(
            field.key(&Key::Character("q".into()), Some("q"), None, ctrl),
            KeyOutcome::Passed
        );
        assert_eq!(
            key(&mut field, named(NamedKey::Escape), none),
            KeyOutcome::Passed
        );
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
            let sign = sign.to_string();
            let key = Key::Character(sign.as_str().into());
            field.key(&key, Some(&sign), None, ModifiersState::empty());
        }
    }

    #[test]
    fn typing_in_a_row_is_undone_at_once_and_a_step_aside_breaks_the_run() {
        let mut field = Field::new("раз".into());
        typed(&mut field, " два");
        field.go(CursorMove::Left, false);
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
        let backspace = Key::Named(NamedKey::Backspace);
        let mut field = Field::new("раз два".into());
        for _ in 0..2 {
            field.key(&backspace, None, None, ModifiersState::empty());
        }
        field.place(0, false);
        field.place(2, true);
        field.key(&backspace, None, None, ModifiersState::empty());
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
        let ctrl = ModifiersState::CONTROL;
        let letter = |field: &mut Field, letter: char, modifiers| {
            let key = Key::Character(letter.to_string().into());
            field.key(&key, None, Some(letter), modifiers)
        };
        let mut field = Field::new("ab".into());
        typed(&mut field, "c");
        field.insert("де");
        assert_eq!(letter(&mut field, 'z', ctrl), KeyOutcome::Edited);
        assert_eq!((field.text.as_str(), field.caret), ("abc", 3));
        assert_eq!(
            letter(&mut field, 'z', ctrl | ModifiersState::SHIFT),
            KeyOutcome::Edited
        );
        assert_eq!((field.text.as_str(), field.caret), ("abcде", 5));
        field.undo_or_redo(true);
        assert_eq!(letter(&mut field, 'y', ctrl), KeyOutcome::Edited);
        assert_eq!(letter(&mut field, 'y', ctrl), KeyOutcome::Moved);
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
