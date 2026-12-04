//! Строка ввода как обычное поле: курсор, выделение, правка и буфер обмена. Позиции - номера
//! символов.

use pepe_core::is_word;

use super::prompt::Ask;
use crate::fuzzy::byte;

/// Куда двигается курсор строки ввода.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
}

impl super::App {
    /// Символ поля ввода окошка (поиска по файлу, по проекту, файла, символа) под указателем.
    fn input_point(&mut self) -> Option<usize> {
        let prompt = self.find.prompt.as_ref()?;
        let (area, scale) = self.pane_frame()?;
        let point = (self.mouse.at.x, self.mouse.at.y);
        let input = prompt.field.input();
        if self.mouse.zone != super::Zone::Pane {
            return None;
        }
        match prompt.ask {
            Ask::Find => self.painter.findbar_input(point, scale, area, input),
            Ask::Grep | Ask::File | Ask::Symbol => {
                let compact = prompt.ask != Ask::Grep;
                self.painter
                    .finder_input(point, scale, (area, compact), input)
            }
            // Остальные строки ввода - в строке статуса: " подпись: текст".
            ask => {
                let line = crate::paint::line_height(scale) as f64;
                let top = crate::paint::text_height(area.height, scale) as f64;
                if point.1 < top || point.1 >= top + line {
                    return None;
                }
                let cell = self.painter.cell_width(scale);
                let prefix = (ask.label().chars().count() + 3) as f32 * cell;

                Some(status_input_at(input, point.0, prefix, cell))
            }
        }
    }

    /// Нажатие в поле ввода окошка: курсор под указатель (с Shift - выделение до него),
    /// второе нажатие подряд в то же место выделяет слово. `true` - нажатие досталось полю.
    pub(super) fn input_click(&mut self) -> bool {
        let Some(at) = self.input_point() else {
            return false;
        };
        let double = self.mouse.input_clicks.press(std::time::Instant::now(), at) > 1;
        let select = self.mouse.modifiers.shift_key();
        if let Some(prompt) = &mut self.find.prompt {
            match double {
                true => prompt.field.select_word(at),
                false => prompt.field.place(at, select),
            }
        }
        // Клавиши - у поля, а не у редактора предпросмотра.
        if let Some(peek) = &mut self.find.grep.peek {
            peek.focused = false;
        }
        self.mouse.input_drag = !double;
        self.redraw();

        true
    }

    /// Указатель двинулся при зажатой кнопке в поле ввода: выделение тянется за ним.
    pub(super) fn input_pull(&mut self) {
        if !self.mouse.input_drag {
            return;
        }
        if let Some(at) = self.input_point()
            && let Some(prompt) = &mut self.find.prompt
        {
            prompt.field.place(at, true);
            self.redraw();
        }
    }
}

/// Символ строки ввода на месте строки статуса под точкой `x`: курсор там - знак `▏` в своей
/// ячейке, символы правее него сдвинуты на ячейку.
fn status_input_at(input: crate::paint::Input, x: f64, left: f32, cell: f32) -> usize {
    let room = usize::MAX / 2;
    let at = crate::paint::input_at(input, x, left, room, cell);
    match at > input.caret {
        true => crate::paint::input_at(input, x, left + cell, room, cell).max(input.caret),
        false => at,
    }
}

/// Поле ввода: текст, курсор и другой конец выделения. Позиции - номера символов.
pub(super) struct Field {
    pub(super) text: String,
    pub(super) caret: usize,
    pub(super) anchor: Option<usize>,
}

impl Field {
    /// Поле с текстом `text`; курсор - в конце.
    pub(super) fn new(text: String) -> Self {
        let caret = text.chars().count();

        Self {
            text,
            caret,
            anchor: None,
        }
    }

    /// Поле для отрисовки.
    pub(super) fn input(&self) -> crate::paint::Input<'_> {
        crate::paint::Input {
            text: &self.text,
            caret: self.caret,
            selection: self.selection(),
        }
    }

    /// Заменяет текст целиком; курсор - в конце.
    pub(super) fn set(&mut self, text: String) {
        self.caret = text.chars().count();
        (self.text, self.anchor) = (text, None);
    }

    /// Выделение: начало и конец по порядку; `None` - ничего не выделено.
    pub(super) fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor.filter(|&anchor| anchor != self.caret)?;

        Some((anchor.min(self.caret), anchor.max(self.caret)))
    }

    pub(super) fn selected_text(&self) -> Option<String> {
        let (from, to) = self.selection()?;

        Some(self.text.chars().skip(from).take(to - from).collect())
    }

    /// Вставляет текст вместо выделения; курсор - после вставленного.
    pub(super) fn insert(&mut self, text: &str) {
        self.erase_selection();
        let at = byte(&self.text, self.caret);
        self.text.insert_str(at, text);
        self.caret += text.chars().count();
    }

    /// Стирает выделение, а без него - символ (или слово, `word`) слева (`back`) или справа.
    pub(super) fn erase(&mut self, back: bool, word: bool) {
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
    pub(super) fn go(&mut self, step: Step, select: bool) {
        if !select && let Some((from, to)) = self.selection() {
            self.anchor = None;
            match step {
                Step::Left => return self.caret = from,
                Step::Right => return self.caret = to,
                _ => {}
            }
        }
        if select {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = match step {
            Step::Left => self.caret.saturating_sub(1),
            Step::Right => (self.caret + 1).min(self.len()),
            Step::WordLeft => self.word(self.caret, false),
            Step::WordRight => self.word(self.caret, true),
            Step::Home => 0,
            Step::End => self.len(),
        };
    }

    /// Ставит курсор на символ `at`; с `select` - выделение от прежнего места.
    pub(super) fn place(&mut self, at: usize, select: bool) {
        if select {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = at.min(self.len());
    }

    pub(super) fn select_all(&mut self) {
        (self.anchor, self.caret) = (Some(0), self.len());
    }

    /// Выделяет слово у символа `at`; не у слова - только ставит курсор.
    pub(super) fn select_word(&mut self, at: usize) {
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
    fn status_line_click_skips_the_caret_cell() {
        let input = crate::paint::Input {
            text: "abcd",
            caret: 1,
            selection: None,
        };
        let at = |x| status_input_at(input, x, 0.0, 10.0);
        assert_eq!(
            [at(3.0), at(14.0), at(17.0), at(33.0), at(48.0)],
            [0, 1, 1, 2, 4]
        );
    }

    #[test]
    fn step_aside_from_a_selection_lands_on_its_edge() {
        let mut field = Field::new("абвгд".into());
        field.place(1, false);
        field.place(3, true);
        field.go(Step::Left, false);
        assert_eq!((field.caret, field.selection()), (1, None));
        field.place(3, true);
        field.go(Step::Right, false);
        assert_eq!((field.caret, field.selection()), (3, None));
    }

    #[test]
    fn steps_stop_at_the_edges() {
        let mut field = Field::new("аб".into());
        field.go(Step::Right, false);
        assert_eq!(field.caret, 2);
        field.go(Step::Home, false);
        field.go(Step::Left, false);
        assert_eq!(field.caret, 0);
        field.go(Step::WordLeft, false);
        assert_eq!(field.caret, 0);
        field.go(Step::End, true);
        field.go(Step::WordRight, true);
        assert_eq!(field.selection(), Some((0, 2)));
    }

    #[test]
    fn erase_takes_the_selection_or_a_word_or_a_sign() {
        let mut field = Field::new("раз два три".into());
        field.erase(true, true);
        assert_eq!(field.text, "раз два ");
        field.erase(true, false);
        assert_eq!(field.text, "раз два");
        field.go(Step::Home, false);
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
}
