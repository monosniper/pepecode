//! Поле ввода, общее для всех строк ввода в редакторе: курсор, выделение, правка, клавиши, мышь.
//! Позиции - номера символов.

use pepe_core::{
    bidi::{Direction, line_direction},
    cells::boundary,
    is_word,
};
use pepe_ui::{
    keys::{KeyAction, Mods},
    util::byte,
};

/// Что стирает нажатие, когда ничего не выделено: символ или слово, слева или справа от курсора.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Erased {
    CharLeft,
    WordLeft,
    CharRight,
    WordRight,
}

/// Текст, который пришёл от клавиатуры или метода ввода (IME).
#[derive(Clone, Debug, PartialEq)]
pub enum TextInput {
    /// Набран клавишей.
    Typed(String),
    /// Набирается через IME и ещё не подтверждён: показан, но в текст не входит. Приходит заново
    /// на каждую перемену, пустой - набор кончился.
    Preedit(Preedit),
    /// Подтверждён в IME.
    Composed(String),
}

/// Неподтверждённый текст IME.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preedit {
    pub text: String,
    /// Символ, перед которым IME показывает курсор; `None` - курсор скрыт.
    pub caret: Option<usize>,
}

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

/// Что сделала с полем клавиша.
#[derive(Debug, PartialEq)]
pub enum KeyOutcome {
    NotHandled,
    Moved,
    Edited,
    /// Ctrl+C или Ctrl+X (`true`): выделенный текст нужно положить в буфер обмена.
    Copy(bool),
    /// Ctrl+V: на место выделения нужно вставить текст из буфера обмена.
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
    /// Последняя серия правок и курсор после неё: следующая такая же правка, начатая с этого места,
    /// продолжает серию.
    last_series: Option<(EditSeries, usize)>,
    composition: Option<Composition>,
}

/// То, что поле показывает, пока набор через IME не подтверждён.
#[derive(Debug)]
struct Composition {
    /// Текст поля с неподтверждённым на месте выделения.
    text: String,
    caret: Option<usize>,
    /// Начало и конец неподтверждённого.
    range: (usize, usize),
}

/// Состояние поля до или после правки, нужное для отмены и возврата.
#[derive(Debug)]
struct FieldSnapshot {
    text: String,
    caret: usize,
    anchor: Option<usize>,
}

/// Вид правки, которая вместе с такими же соседними отменяется за один раз.
#[derive(Debug, Clone, Copy, PartialEq)]
enum EditSeries {
    Type,
    /// Стирание символов без выделения, влево (`true`) или вправо.
    Erase(bool),
}

impl Field {
    /// Создаёт поле с текстом `text` и курсором в конце.
    pub fn new(text: String) -> Self {
        let caret = text.chars().count();

        Self {
            text,
            caret,
            anchor: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_series: None,
            composition: None,
        }
    }

    pub fn input(&self) -> pepe_ui::draw::InputView<'_> {
        if let Some(composition) = &self.composition {
            return pepe_ui::draw::InputView {
                text: &composition.text,
                caret: composition.caret,
                selection: None,
                preedit: Some(composition.range),
            };
        }

        pepe_ui::draw::InputView {
            text: &self.text,
            caret: Some(self.caret),
            selection: self.selection(),
            preedit: None,
        }
    }

    /// Показывает неподтверждённый текст IME на месте выделения; пустой - перестаёт показывать.
    pub fn compose(&mut self, preedit: &Preedit) {
        self.composition = None;
        if preedit.text.is_empty() {
            return;
        }
        let (start, end) = self.selection().unwrap_or((self.caret, self.caret));
        let mut text = self.text.clone();
        text.replace_range(byte(&text, start)..byte(&text, end), &preedit.text);
        self.composition = Some(Composition {
            text,
            caret: preedit.caret.map(|caret| start + caret),
            range: (start, start + preedit.text.chars().count()),
        });
    }

    /// Заменяет весь текст и ставит курсор в конец.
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
        let (start, end) = self.selection()?;

        Some(self.text.chars().skip(start).take(end - start).collect())
    }

    /// Вставляет текст вместо выделения и ставит курсор после него.
    pub fn insert(&mut self, text: &str) {
        self.edit(None, |field| field.replace_selection(text));
    }

    /// Стирает выделение, а если его нет - `erased`.
    pub fn erase(&mut self, erased: Erased) {
        self.edit(None, |field| field.delete_chars(erased));
    }

    /// Отменяет правку вместе с курсором и выделением. `false` - отменять нечего.
    pub fn undo(&mut self) -> bool {
        self.restore(true)
    }

    /// Возвращает отменённую правку. `false` - возвращать нечего.
    pub fn redo(&mut self) -> bool {
        self.restore(false)
    }

    fn restore(&mut self, is_undo: bool) -> bool {
        let Some(snapshot) = (if is_undo {
            &mut self.undo
        } else {
            &mut self.redo
        })
        .pop() else {
            return false;
        };
        let current = self.snapshot();
        (if is_undo {
            &mut self.redo
        } else {
            &mut self.undo
        })
        .push(current);
        (self.text, self.caret, self.anchor) = (snapshot.text, snapshot.caret, snapshot.anchor);
        self.last_series = None;

        true
    }

    /// Выполняет правку `change` и запоминает прежнее состояние для отмены. Правка вида `series`
    /// без выделения, начатая там, где кончилась прошлая такая же, отменяется вместе с ней.
    fn edit(&mut self, series: Option<EditSeries>, change: impl FnOnce(&mut Self)) {
        let series = series.filter(|_| self.selection().is_none());
        let is_continuation =
            series.is_some() && self.last_series == series.map(|series| (series, self.caret));
        let old_snapshot = self.snapshot();
        self.composition = None;
        change(self);
        if self.text == old_snapshot.text {
            return;
        }
        if !is_continuation {
            self.undo.push(old_snapshot);
        }
        self.redo.clear();
        self.last_series = series.map(|series| (series, self.caret));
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
        let byte_index = byte(&self.text, self.caret);
        self.text.insert_str(byte_index, text);
        self.caret += text.chars().count();
    }

    fn delete_chars(&mut self, erased: Erased) {
        if self.erase_selection() {
            return;
        }
        let target = match erased {
            Erased::CharLeft => self.step(false),
            Erased::WordLeft => self.word(self.caret, false),
            Erased::CharRight => self.step(true),
            Erased::WordRight => self.word(self.caret, true),
        };
        let (start, end) = (target.min(self.caret), target.max(self.caret));
        self.text
            .replace_range(byte(&self.text, start)..byte(&self.text, end), "");
        self.caret = start;
    }

    /// Двигает курсор. С `select` выделение тянется за ним, без него снимается, причём шаг влево
    /// или вправо ставит курсор на край бывшего выделения.
    pub fn move_caret(&mut self, movement: CaretMove, select: bool) {
        if !select && let Some((start, end)) = self.selection() {
            self.anchor = None;
            match movement {
                CaretMove::Left => return self.caret = start,
                CaretMove::Right => return self.caret = end,
                _ => {}
            }
        }
        if select {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = match movement {
            CaretMove::Left => self.step(false),
            CaretMove::Right => self.step(true),
            CaretMove::WordLeft => self.word(self.caret, false),
            CaretMove::WordRight => self.word(self.caret, true),
            CaretMove::Home => 0,
            CaretMove::End => self.len(),
        };
    }

    /// Ставит курсор перед символом `index`; с `select` выделяет текст от прежнего места курсора.
    pub fn place(&mut self, index: usize, select: bool) {
        if select {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.composition = None;
        self.caret = boundary(&self.text, index, false);
    }

    /// Обрабатывает `click_count`-е подряд нажатие мыши на символ `index`: первое ставит курсор (с
    /// `extend` - выделяет от прежнего места), второе выделяет слово, третье - весь текст.
    pub fn press(&mut self, index: usize, click_count: usize, extend: bool) {
        match click_count {
            0 | 1 => self.place(index, extend),
            2 => self.select_word(index),
            _ => self.select_all(),
        }
    }

    /// Обрабатывает ли поле действие `action` с набранным `text` при зажатых `mods`: движение
    /// курсора, стирание, выделение всего, отмену и возврат, буфер обмена, ввод текста без Ctrl,
    /// Alt и Super.
    pub fn handles(action: Option<KeyAction>, text: Option<&str>, mods: Mods) -> bool {
        let is_typed_text = || {
            let has_no_modifiers =
                !mods.has(Mods::CTRL) && !mods.has(Mods::ALT) && !mods.has(Mods::SUPER);
            has_no_modifiers && text.is_some_and(|text| !text.chars().any(char::is_control))
        };
        let is_field_action = matches!(
            action,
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

        is_field_action || is_typed_text()
    }

    /// Выполняет действие `action` с набранным `text` при зажатых `mods`. Копирование, вырезание и
    /// вставку поле только возвращает в ответе: их делает владелец буфера обмена. На всё, что не
    /// берёт `handles`, отвечает `KeyOutcome::NotHandled`.
    pub fn key(&mut self, action: Option<KeyAction>, text: Option<&str>, mods: Mods) -> KeyOutcome {
        if !Self::handles(action, text, mods) {
            return KeyOutcome::NotHandled;
        }
        self.composition = None;
        let movement = match action {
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
        if let Some(movement) = movement {
            let movement = match movement {
                CaretMove::Left if self.is_right_to_left() => CaretMove::Right,
                CaretMove::Right if self.is_right_to_left() => CaretMove::Left,
                CaretMove::WordLeft if self.is_right_to_left() => CaretMove::WordRight,
                CaretMove::WordRight if self.is_right_to_left() => CaretMove::WordLeft,
                movement => movement,
            };
            self.move_caret(movement, mods.has(Mods::SHIFT));
            return KeyOutcome::Moved;
        }
        match action {
            Some(action @ (KeyAction::EditBackspace | KeyAction::EditDeleteWordLeft)) => {
                let erased = match action {
                    KeyAction::EditBackspace => Erased::CharLeft,
                    _ => Erased::WordLeft,
                };
                self.edit(Some(EditSeries::Erase(true)), |field| {
                    field.delete_chars(erased)
                })
            }
            Some(action @ (KeyAction::EditDelete | KeyAction::EditDeleteWordRight)) => {
                let erased = match action {
                    KeyAction::EditDelete => Erased::CharRight,
                    _ => Erased::WordRight,
                };
                self.edit(Some(EditSeries::Erase(false)), |field| {
                    field.delete_chars(erased)
                })
            }
            Some(KeyAction::EditSelectAll) => {
                self.select_all();
                return KeyOutcome::Moved;
            }
            Some(action @ (KeyAction::EditUndo | KeyAction::EditRedo)) => {
                return match self.restore(action == KeyAction::EditUndo) {
                    true => KeyOutcome::Edited,
                    false => KeyOutcome::Moved,
                };
            }
            Some(action @ (KeyAction::EditCopy | KeyAction::EditCut)) => {
                return KeyOutcome::Copy(action == KeyAction::EditCut);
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

    /// Выделяет слово, которого касается позиция `index`; если слова там нет, только ставит курсор.
    pub fn select_word(&mut self, index: usize) {
        let index = index.min(self.len());
        let byte_index = byte(&self.text, index);
        let (head, tail) = self.text.split_at(byte_index);
        let start = index - head.chars().rev().take_while(|&char| is_word(char)).count();
        let end = index + tail.chars().take_while(|&char| is_word(char)).count();
        (self.anchor, self.caret) = ((start < end).then_some(start), end);
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    /// Соседняя с курсором граница графем.
    fn step(&self, forward: bool) -> usize {
        match forward {
            true => boundary(&self.text, self.caret + 1, true),
            false => boundary(&self.text, self.caret.saturating_sub(1), false),
        }
    }

    /// Идёт ли справа налево строка с курсором: у каждой строки поля направление своё. Стрелка влево
    /// ведёт в такой строке к следующей букве.
    fn is_right_to_left(&self) -> bool {
        let (head, tail) = self.text.split_at(byte(&self.text, self.caret));
        let start = head.rfind('\n').map_or(0, |newline| newline + 1);
        let end = tail
            .find('\n')
            .map_or(self.text.len(), |len| head.len() + len);

        line_direction(&self.text[start..end]) == Some(Direction::RightToLeft)
    }

    /// Граница слова от позиции `index`: с `forward` - конец следующего слова, иначе начало
    /// предыдущего.
    fn word(&self, index: usize, forward: bool) -> usize {
        let (head, tail) = self.text.split_at(byte(&self.text, index));
        let target = match forward {
            true => index + pepe_core::word_step_len(tail.chars()),
            false => index - pepe_core::word_step_len(head.chars().rev()),
        };

        boundary(&self.text, target, forward)
    }

    /// Стирает выделенное; `false` - выделения не было.
    fn erase_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        self.text
            .replace_range(byte(&self.text, start)..byte(&self.text, end), "");
        (self.caret, self.anchor) = (start, None);

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_ui::keys::Context;

    /// Нажимает `shortcut` в поле строки ввода при раскладке по умолчанию.
    fn key(field: &mut Field, shortcut: &str) -> KeyOutcome {
        let pressed = crate::keymap::key_press::press::pressed(shortcut);
        let action = (pressed.shortcut()).and_then(|shortcut| {
            crate::keymap::Bindings::default().find(shortcut, &[Context::Prompt])
        });
        field.key(action, pressed.text.as_deref(), pressed.mods)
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
    fn steps_and_erasing_go_over_whole_signs() {
        let mut field = Field::new("a👍\u{1f3fd}e\u{301}🇺🇿".into());
        let mut carets = Vec::new();
        for _ in 0..5 {
            carets.push(field.caret);
            field.move_caret(CaretMove::Left, false);
        }
        assert_eq!(carets, [7, 5, 3, 1, 0]);
        field.place(2, false);
        assert_eq!(field.caret, 1, "внутрь знака курсор не встаёт");
        key(&mut field, "Delete");
        assert_eq!(field.text, "ae\u{301}🇺🇿");
        key(&mut field, "End");
        key(&mut field, "Backspace");
        key(&mut field, "Backspace");
        assert_eq!((field.text.as_str(), field.caret), ("a", 1));
    }

    #[test]
    fn arrows_follow_the_direction_of_the_text() {
        let mut field = Field::new("שלום abc".into());
        field.place(0, false);
        key(&mut field, "Left");
        assert_eq!(field.caret, 1);
        key(&mut field, "Ctrl+Left");
        assert_eq!(field.caret, 4);
        key(&mut field, "Shift+Right");
        assert_eq!(field.selection(), Some((3, 4)));
        key(&mut field, "Ctrl+Right");
        assert_eq!(field.caret, 0);
        let mut field = Field::new("abc שלום".into());
        key(&mut field, "Left");
        assert_eq!(field.caret, 7, "строка слева направо");
        for (shortcut, caret) in [
            ("Ctrl+Left", 4),
            ("Right", 5),
            ("Ctrl+Right", 8),
            ("Home", 0),
            ("Ctrl+Right", 3),
        ] {
            key(&mut field, shortcut);
            assert_eq!(field.caret, caret, "{shortcut}");
        }
    }

    #[test]
    fn arrows_follow_the_direction_of_the_line_with_the_caret() {
        for (text, caret) in [("שלום\nabc", 6), ("abc\nשלום", 1)] {
            let mut field = Field::new(text.into());
            field.place(caret, false);
            key(&mut field, "Right");
            assert_eq!(field.caret, caret + 1, "{text:?}");
        }
        for (text, caret) in [("שלום\nabc", 1), ("abc\nשלום", 6)] {
            let mut field = Field::new(text.into());
            field.place(caret, false);
            key(&mut field, "Right");
            assert_eq!(field.caret, caret - 1, "{text:?}");
        }
    }

    #[test]
    fn preedit_is_shown_in_place_of_the_selection_until_confirmed() {
        let preedit = |text: &str, caret| Preedit {
            text: text.into(),
            caret,
        };
        let mut field = Field::new("раз два".into());
        field.select_word(5);
        field.compose(&preedit("你好", Some(1)));
        let input = field.input();
        assert_eq!((input.text, input.caret), ("раз 你好", Some(5)));
        assert_eq!((input.preedit, input.selection), (Some((4, 6)), None));
        assert_eq!(field.text, "раз два");
        field.compose(&preedit("你", None));
        assert_eq!((field.input().text, field.input().caret), ("раз 你", None));
        field.compose(&Preedit::default());
        assert_eq!(field.input().text, "раз два");
        assert_eq!(field.input().selection, Some((4, 7)));
        // Правка и движение курсора неподтверждённое убирают.
        field.compose(&preedit("你", Some(1)));
        field.insert("你");
        assert_eq!(
            (field.input().text, field.input().preedit),
            ("раз 你", None)
        );
        field.compose(&preedit("好", Some(1)));
        key(&mut field, "Home");
        assert_eq!(field.input().text, "раз 你");
        field.undo();
        assert_eq!(field.text, "раз два");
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
        field.erase(Erased::WordLeft);
        assert_eq!(field.text, "раз два ");
        field.erase(Erased::CharLeft);
        assert_eq!(field.text, "раз два");
        field.move_caret(CaretMove::Home, false);
        field.erase(Erased::WordRight);
        assert_eq!(field.text, " два");
        field.select_all();
        field.erase(Erased::CharLeft);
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
        // Сочетание с Ctrl не набирает текст, а Escape поле не обрабатывает.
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

    fn type_text(field: &mut Field, text: &str) {
        for char in text.chars() {
            field.key(None, Some(&char.to_string()), Mods::NONE);
        }
    }

    #[test]
    fn typing_in_a_row_is_undone_at_once_and_a_step_aside_breaks_the_run() {
        let mut field = Field::new("раз".into());
        type_text(&mut field, " два");
        field.move_caret(CaretMove::Left, false);
        type_text(&mut field, "!");
        assert_eq!(field.text, "раз дв!а");
        assert!(field.undo());
        assert_eq!((field.text.as_str(), field.caret), ("раз два", 6));
        assert!(field.undo());
        assert_eq!((field.text.as_str(), field.caret), ("раз", 3));
        assert!(!field.undo());
        assert!(field.redo());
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
        field.undo();
        assert_eq!(
            (field.text.as_str(), field.selection()),
            ("раз д", Some((0, 2)))
        );
        field.undo();
        assert_eq!((field.text.as_str(), field.caret), ("раз два", 7));
    }

    #[test]
    fn undone_cut_brings_back_the_text_and_the_selection() {
        let mut field = Field::new("раз два".into());
        field.place(4, false);
        field.place(1, true);
        field.erase(Erased::CharLeft);
        assert_eq!(field.text, "рдва");
        field.undo();
        assert_eq!(field.text, "раз два");
        assert_eq!((field.caret, field.anchor), (1, Some(4)));
    }

    #[test]
    fn paste_is_undone_and_redone_by_keys() {
        let mut field = Field::new("ab".into());
        type_text(&mut field, "c");
        field.insert("де");
        assert_eq!(key(&mut field, "Ctrl+Z"), KeyOutcome::Edited);
        assert_eq!((field.text.as_str(), field.caret), ("abc", 3));
        assert_eq!(key(&mut field, "Ctrl+Shift+Z"), KeyOutcome::Edited);
        assert_eq!((field.text.as_str(), field.caret), ("abcде", 5));
        field.undo();
        assert_eq!(key(&mut field, "Ctrl+Y"), KeyOutcome::Edited);
        assert_eq!(key(&mut field, "Ctrl+Y"), KeyOutcome::Moved);
        // Набор после вставки отменяется отдельно от неё, а новая правка стирает возвраты.
        type_text(&mut field, "ж");
        field.undo();
        assert_eq!(field.text, "abcде");
        type_text(&mut field, "ё");
        assert!(!field.redo());
    }

    #[test]
    fn replaced_text_does_not_join_the_typing() {
        let mut field = Field::new(String::new());
        type_text(&mut field, "fo");
        field.set("foo".into());
        type_text(&mut field, "d");
        field.undo();
        assert_eq!(field.text, "foo");
        field.undo();
        assert_eq!(field.text, "fo");
    }
}
