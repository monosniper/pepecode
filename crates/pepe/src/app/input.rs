//! Строка ввода как обычное поле: курсор, выделение, правка и буфер обмена. Позиции - номера
//! символов.

use super::prompt::{Ask, Prompt};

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
        let prompt = self.prompt.as_ref()?;
        let surface = self.surface.as_ref()?;
        let window = surface.window();
        let (area, scale) = (
            super::pane(window, self.split),
            super::scale(window, self.split),
        );
        let point = (self.pointer.x, self.pointer.y);
        let input = prompt.input();
        if self.zone != super::Zone::Pane {
            return None;
        }
        match prompt.ask {
            Ask::Find => self.painter.findbar_input(point, scale, area, input),
            Ask::Grep | Ask::File | Ask::Symbol => {
                self.painter.finder_input(point, scale, area, input)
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

                Some(crate::paint::input_at(
                    input,
                    point.0,
                    prefix,
                    usize::MAX / 2,
                    cell,
                ))
            }
        }
    }

    /// Нажатие в поле ввода окошка: курсор под указатель (с Shift - выделение до него),
    /// второе нажатие подряд в то же место выделяет слово. `true` - нажатие досталось полю.
    pub(super) fn input_click(&mut self) -> bool {
        let Some(at) = self.input_point() else {
            return false;
        };
        let now = std::time::Instant::now();
        let double = (self.input_clicked.replace((now, at))).is_some_and(|(then, was)| {
            was == at && now - then <= std::time::Duration::from_millis(400)
        });
        let select = self.modifiers.shift_key();
        if let Some(prompt) = &mut self.prompt {
            match double {
                true => prompt.select_word(at),
                false => prompt.place(at, select),
            }
        }
        // Клавиши - у поля, а не у редактора предпросмотра.
        if let Some(peek) = &mut self.grep.peek {
            peek.focused = false;
        }
        self.input_drag = !double;
        self.redraw();

        true
    }

    /// Указатель двинулся при зажатой кнопке в поле ввода: выделение тянется за ним.
    pub(super) fn input_pull(&mut self) {
        if !self.input_drag {
            return;
        }
        if let Some(at) = self.input_point()
            && let Some(prompt) = &mut self.prompt
        {
            prompt.place(at, true);
            self.redraw();
        }
    }
}

impl Prompt {
    /// Строка ввода вопроса `ask` с текстом `text`; курсор - в конце.
    pub(super) fn new(ask: Ask, text: String) -> Self {
        let caret = text.chars().count();

        Self {
            ask,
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

    /// Выделяет слово у символа `at`.
    pub(super) fn select_word(&mut self, at: usize) {
        let at = at.min(self.len());
        let signs: Vec<char> = self.text.chars().collect();
        let part = |sign: &char| sign.is_alphanumeric() || *sign == '_';
        let from = at
            - signs[..at]
                .iter()
                .rev()
                .take_while(|sign| part(sign))
                .count();
        let to = at + signs[at..].iter().take_while(|sign| part(sign)).count();
        (self.anchor, self.caret) = (Some(from), to);
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    /// Граница слова от символа `at`: вправо (`forward`) - за концом следующего слова, влево -
    /// у начала предыдущего.
    fn word(&self, at: usize, forward: bool) -> usize {
        let signs: Vec<char> = self.text.chars().collect();
        let part = |sign: char| sign.is_alphanumeric() || sign == '_';
        let mut at = at;
        if forward {
            while at < signs.len() && !part(signs[at]) {
                at += 1;
            }
            while at < signs.len() && part(signs[at]) {
                at += 1;
            }
        } else {
            while at > 0 && !part(signs[at - 1]) {
                at -= 1;
            }
            while at > 0 && part(signs[at - 1]) {
                at -= 1;
            }
        }

        at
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

/// Байт, с которого начинается символ номер `index`.
fn byte(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(at, _)| at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_moves_selects_and_edits_like_an_input() {
        let mut prompt = Prompt::new(Ask::Find, "раз два три".into());
        prompt.go(Step::WordLeft, false);
        assert_eq!(prompt.caret, 8);
        prompt.go(Step::WordLeft, true);
        assert_eq!(prompt.selected_text().as_deref(), Some("два "));
        prompt.insert("2 ");
        assert_eq!(prompt.text, "раз 2 три");
        prompt.go(Step::Home, false);
        prompt.erase(false, true);
        assert_eq!(prompt.text, " 2 три");
        prompt.select_all();
        prompt.erase(true, false);
        assert_eq!((prompt.text.as_str(), prompt.caret), ("", 0));
        prompt.set("ab_cd ef".into());
        prompt.select_word(2);
        assert_eq!(prompt.selected_text().as_deref(), Some("ab_cd"));
    }
}
