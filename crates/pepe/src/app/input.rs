//! Поле ввода - один элемент на все строки ввода: курсор, выделение, правка, клавиши, мышь.
//! Позиции - номера символов.

use pepe_core::is_word;

use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::{Zone, prompt::Ask};
use crate::{
    fuzzy::byte,
    paint::{self, FieldSpot},
};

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

/// Что клавиша сделала с полем.
#[derive(Debug, PartialEq)]
pub(super) enum Keyed {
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

impl super::App {
    /// Поле ввода под указателем: номер для подсветки (на экране настроек - строка), место и
    /// точка указателя в его системе.
    pub(super) fn field_under(&mut self) -> Option<(usize, FieldSpot, (f64, f64))> {
        self.field_near()
            .filter(|(_, spot, point)| spot.rect.contains(*point))
    }

    /// Поле ввода, к которому относится указатель, где бы он ни был: протяжка выделения
    /// продолжается и за краями поля.
    fn field_near(&mut self) -> Option<(usize, FieldSpot, (f64, f64))> {
        let window = self.surface.as_ref()?.window();
        let (pane, scale) = (
            super::pane(window, self.split),
            super::scale(window, self.split),
        );
        let layout = super::layout(window, self.split);
        let at = (self.mouse.at.x, self.mouse.at.y);
        let in_pane = self.mouse.zone == Zone::Pane;
        let ask = self.find.prompt.as_ref().map(|prompt| prompt.ask);
        match ask {
            // Окошко веток - под заголовком окна поверх всего.
            Some(Ask::Branch | Ask::Checkout) => {
                let size = window.inner_size();
                let title = layout.title.height;
                let area = (
                    size.width as usize,
                    (size.height as usize).saturating_sub(title),
                );
                let (left, lines) = self.branch_lines();
                let spot = (self.painter).branches_field(scale, area, (left, lines.len()));
                let point = (self.mouse.window.x, self.mouse.window.y - title as f64);
                Some((0, spot, point))
            }
            Some(Ask::Find) if in_pane => Some((0, self.painter.findbar_field(scale, pane), at)),
            Some(ask @ (Ask::Grep | Ask::File)) if in_pane => {
                let count = self.find.hits.len();
                let spot = (self.painter).finder_field(scale, (pane, ask == Ask::File, count));
                Some((0, spot, at))
            }
            _ if self.setup.shown.is_some() && in_pane => {
                let (section, picked) = self.setup.shown?;
                let rows = self.setup_rows(section);
                let file = super::setup::settings_file();
                let form = paint::Form {
                    sections: &super::setup::SECTIONS,
                    section,
                    rows: &rows,
                    picked,
                    scroll: self.setup.scroll,
                    file: &file,
                    editing: None,
                };
                let (row, spot) = self.painter.form_field(at, scale, &form, pane)?;
                Some((row, spot, at))
            }
            Some(_) if self.mouse.zone == Zone::Status && self.status_prompt().is_some() => {
                let line = self.status_line();
                let status = paint::Status {
                    path: &line.path,
                    problems: (0, 0),
                    text: &line.text,
                    notice: None,
                    job: None,
                    input: None,
                    items: &line.items,
                    served: line.served,
                    position: &line.position,
                };
                let spot = (self.painter).status_spot(layout.status.width, scale, &status);
                let point = (
                    self.mouse.window.x - layout.status.left as f64,
                    self.mouse.window.y - layout.status.top as f64,
                );
                Some((0, spot, point))
            }
            _ => None,
        }
    }

    /// Символ открытой строки ввода у указателя; `within` - только над самим полем.
    fn field_point(&mut self, within: bool) -> Option<usize> {
        let (_, spot, point) = match within {
            true => self.field_under()?,
            false => self.field_near()?,
        };
        let scale = self.pane_frame()?.1;
        let input = self.find.prompt.as_ref()?.field.input();

        self.painter.field_hit(scale, spot, input, point)
    }

    /// Нажатие в поле ввода: курсор под указатель (с Shift - выделение до него), второе
    /// нажатие подряд выделяет слово, третье - всё. `true` - нажатие досталось полю.
    pub(super) fn input_click(&mut self) -> bool {
        let Some(at) = self.field_point(true) else {
            return false;
        };
        let count = self.mouse.input_clicks.press(std::time::Instant::now(), at);
        let extend = self.mouse.modifiers.shift_key();
        if let Some(prompt) = &mut self.find.prompt {
            prompt.field.press(at, count, extend);
        }
        // Клавиши - у поля, а не у редактора предпросмотра.
        if let Some(peek) = &mut self.find.grep.peek {
            peek.focused = false;
        }
        self.mouse.input_drag = count == 1;
        self.redraw();

        true
    }

    /// Указатель двинулся при зажатой кнопке в поле ввода: выделение тянется за ним.
    pub(super) fn input_pull(&mut self) {
        if !self.mouse.input_drag {
            return;
        }
        if let Some(at) = self.field_point(false)
            && let Some(prompt) = &mut self.find.prompt
        {
            prompt.field.place(at, true);
            self.redraw();
        }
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
            caret: Some(self.caret),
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

    /// Нажатие мыши на символ `at`, `count`-е подряд: первое ставит курсор (с `extend` -
    /// выделение от прежнего места), второе выделяет слово, третье - всё.
    pub(super) fn press(&mut self, at: usize, count: usize, extend: bool) {
        match count {
            0 | 1 => self.place(at, extend),
            2 => self.select_word(at),
            _ => self.select_all(),
        }
    }

    /// Клавиша `key` с набранным `text`, буквой сочетания `letter` и зажатыми `modifiers`:
    /// стрелки, Home и End (с Ctrl - по словам, с Shift - выделяя), Backspace и Delete (с Ctrl
    /// - слово), Ctrl+A, ввод текста; Ctrl+C, Ctrl+X, Ctrl+V - решает владелец буфера обмена.
    pub(super) fn key(
        &mut self,
        key: &Key,
        text: Option<&str>,
        letter: Option<char>,
        modifiers: ModifiersState,
    ) -> Keyed {
        let ctrl = modifiers.control_key();
        let step = match key {
            Key::Named(NamedKey::ArrowLeft) if ctrl => Some(Step::WordLeft),
            Key::Named(NamedKey::ArrowLeft) => Some(Step::Left),
            Key::Named(NamedKey::ArrowRight) if ctrl => Some(Step::WordRight),
            Key::Named(NamedKey::ArrowRight) => Some(Step::Right),
            Key::Named(NamedKey::Home) => Some(Step::Home),
            Key::Named(NamedKey::End) => Some(Step::End),
            _ => None,
        };
        if let Some(step) = step {
            self.go(step, modifiers.shift_key());
            return Keyed::Moved;
        }
        match (key, text) {
            (Key::Named(NamedKey::Backspace), _) => self.erase(true, ctrl),
            (Key::Named(NamedKey::Delete), _) => self.erase(false, ctrl),
            _ if ctrl => {
                return match letter {
                    Some('a') => {
                        self.select_all();
                        Keyed::Moved
                    }
                    Some(letter @ ('c' | 'x')) => Keyed::Copy(letter == 'x'),
                    Some('v') => Keyed::Paste,
                    _ => Keyed::Passed,
                };
            }
            (_, Some(text))
                if !modifiers.alt_key()
                    && !modifiers.super_key()
                    && !text.chars().any(char::is_control) =>
            {
                self.insert(text)
            }
            _ => return Keyed::Passed,
        }

        Keyed::Edited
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
        assert_eq!(key(&mut field, named(NamedKey::Home), none), Keyed::Moved);
        assert_eq!(
            key(&mut field, named(NamedKey::ArrowRight), ctrl | shift),
            Keyed::Moved
        );
        assert_eq!(field.selected_text().as_deref(), Some("раз"));
        assert_eq!(
            key(&mut field, named(NamedKey::Delete), none),
            Keyed::Edited
        );
        assert_eq!(field.text, " два");
        key(&mut field, named(NamedKey::End), none);
        assert_eq!(
            key(&mut field, named(NamedKey::Backspace), ctrl),
            Keyed::Edited
        );
        assert_eq!(field.text, " ");
        key(&mut field, named(NamedKey::ArrowLeft), shift);
        assert_eq!(field.selection(), Some((0, 1)));
        assert_eq!(
            field.key(&Key::Character("ж".into()), Some("ж"), None, none),
            Keyed::Edited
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
        assert_eq!(letter(&mut field, 'a'), Keyed::Moved);
        assert_eq!(field.selection(), Some((0, 1)));
        assert_eq!(letter(&mut field, 'c'), Keyed::Copy(false));
        assert_eq!(letter(&mut field, 'x'), Keyed::Copy(true));
        assert_eq!(letter(&mut field, 'v'), Keyed::Paste);
        assert_eq!(letter(&mut field, 'q'), Keyed::Passed);
        // Сочетание с Ctrl текст не набирает, Escape - не клавиша поля.
        assert_eq!(
            field.key(&Key::Character("q".into()), Some("q"), None, ctrl),
            Keyed::Passed
        );
        assert_eq!(
            key(&mut field, named(NamedKey::Escape), none),
            Keyed::Passed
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
}
