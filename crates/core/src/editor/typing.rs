//! Правка текста: набор и парные символы, отступ и новая строка, копия и вырезание строк, удаление,
//! замена.

use std::{
    ops::Range,
    sync::{Arc, atomic::Ordering},
};

use super::history::Edit;
use super::{EDITS, Editor, Motion};
use crate::buffer::TextPosition;

impl Editor {
    /// Отступ строки `line` до символа `column`.
    pub(super) fn indent(&self, line: usize, column: usize) -> String {
        (self.buffer.content(line).chars())
            .take(column)
            .take_while(|ch| matches!(ch, ' ' | '\t'))
            .collect()
    }

    /// Вставляет вместо выделения перевод строки с отступом текущей. Между парными скобками
    /// раскрывает блок: курсор встаёт на новую строку на шаг правее, а закрывающая скобка - на
    /// следующую за ней. После открывающей скобки новая строка тоже на шаг правее.
    pub(super) fn new_line(&mut self) -> bool {
        let (line_break, indent_unit) = (self.buffer.line_break, self.indentation.unit());
        if self.between_pair(false) {
            let line = self.caret_position.line;
            let indent = self.indent(line, usize::MAX);
            let text = format!("{line_break}{indent}{indent_unit}{line_break}{indent}");
            let range = self.selected();
            let is_changed = self.edit(
                range.clone(),
                &self.normalize_line_breaks(&text, range),
                false,
            );
            let caret_position = TextPosition {
                line: line + 1,
                column: indent.chars().count() + indent_unit.len(),
            };
            (self.caret_position, self.anchor, self.goal_column) =
                (caret_position, caret_position, caret_position.column);

            return is_changed;
        }
        let start = self
            .selection()
            .map_or(self.caret_position, |(start, _)| start);
        let indent = self.indent(start.line, start.column);
        let text_before: String = (self.buffer.content(start.line).chars())
            .take(start.column)
            .collect();
        let indent_unit = match text_before.trim_end().ends_with(['{', '(', '[']) {
            true => indent_unit,
            false => "",
        };
        let text = format!("{line_break}{indent}{indent_unit}");
        let range = self.selected();

        self.edit(
            range.clone(),
            &self.normalize_line_breaks(&text, range),
            false,
        )
    }

    /// См. `Command::Duplicate`.
    pub(super) fn duplicate(&mut self) -> bool {
        let (first_line, last_line) = self.main_caret().lines();
        let lines_start = self.buffer.index(TextPosition {
            line: first_line,
            column: 0,
        });
        let lines_end = self.buffer.index(TextPosition {
            line: last_line,
            column: self.buffer.line_len(last_line),
        });
        let copied_text = self.buffer.text.slice(lines_start..lines_end).to_string();
        let inserted_text = self.separate_line_breaks(
            format!("{}{copied_text}", self.buffer.line_break),
            lines_end..lines_end,
        );
        let (position, anchor) = (self.caret_position, self.anchor);
        if !self.edit(lines_end..lines_end, &inserted_text, false) {
            return false;
        }
        let move_to_copy = |position: TextPosition| TextPosition {
            line: position.line + last_line - first_line + 1,
            ..position
        };
        (self.caret_position, self.anchor) = (move_to_copy(position), move_to_copy(anchor));
        self.goal_column = self.caret_position.column;

        true
    }

    /// См. `Command::CutLine`.
    pub(super) fn cut_line(&mut self) -> bool {
        let TextPosition { line, column } = self.caret_position;
        let goal_column = self.row_column(self.caret_position);
        let line_start = |line| self.buffer.index(TextPosition { line, column: 0 });
        let (range, next_line) = match (line + 1 < self.buffer.line_count(), line) {
            (true, _) => (line_start(line)..line_start(line + 1), line),
            (false, 0) => (0..self.buffer.len_chars(), 0),
            (false, line) => {
                let end = TextPosition {
                    line: line - 1,
                    column: self.len(line - 1),
                };

                (self.buffer.index(end)..self.buffer.len_chars(), line - 1)
            }
        };
        if !self.remove(range) {
            return false;
        }
        let position = TextPosition {
            line: next_line,
            column: column.min(self.len(next_line)),
        };
        (self.caret_position, self.anchor, self.goal_column) = (position, position, goal_column);

        true
    }

    /// См. `Command::InsertLine`.
    pub(super) fn insert_line(&mut self, text: &str) -> bool {
        let (position, goal_column, old_line_count) = (
            self.caret_position,
            self.goal_column,
            self.buffer.line_count(),
        );
        let insert_index = self.buffer.index(TextPosition {
            line: position.line,
            column: 0,
        });
        if !self.edit(
            insert_index..insert_index,
            &self.normalize_line_breaks(text, insert_index..insert_index),
            false,
        ) {
            return false;
        }
        let position = TextPosition {
            line: position.line + self.buffer.line_count() - old_line_count,
            ..position
        };
        (self.caret_position, self.anchor, self.goal_column) = (position, position, goal_column);

        true
    }

    /// См. `Command::Delete`.
    pub(super) fn delete(&mut self, motion: Motion) -> bool {
        let mut range = self.selected();
        // Backspace между пустыми парными символами удаляет оба.
        if range.is_empty() && matches!(motion, Motion::Left) && self.between_pair(true) {
            return self.edit(range.start - 1..range.start + 1, "", false);
        }
        if range.is_empty() {
            let target_index = self.buffer.index(self.motion_target(motion, true));
            range = range.start.min(target_index)..range.start.max(target_index);
        }

        self.edit(range, "", false)
    }

    /// Убирает символы `range`. Одиночные `\r` и `\n` по краям остаются двумя переводами строки:
    /// новый перевод сливается с `\r` вместо `\n`.
    pub(super) fn remove(&mut self, range: Range<usize>) -> bool {
        let rope = &self.buffer.text;
        let is_joined = !range.is_empty()
            && range.start > 0
            && range.end < rope.len_chars()
            && (rope.char(range.start - 1), rope.char(range.end)) == ('\r', '\n');

        self.edit(range, if is_joined { "\n" } else { "" }, false)
    }

    /// См. `Command::Replace`.
    pub(super) fn replace(&mut self, edits: Vec<(TextPosition, TextPosition, String)>) -> bool {
        let mut is_changed = false;
        for (start, end, text) in edits {
            let start = self.buffer.index(self.clamp(start));
            let range = start..self.buffer.index(self.clamp(end)).max(start);
            if self.edit(
                range.clone(),
                &self.normalize_line_breaks(&text, range),
                false,
            ) {
                if let Some(edit) = self.undo.last_mut() {
                    Arc::make_mut(edit).undone_with_previous = is_changed;
                }
                is_changed = true;
            }
        }

        is_changed
    }

    /// См. `Command::ReplaceElsewhere`. Возвращает символ, за который держится верх экрана, и на
    /// сколько рядов верх ниже него: ряды посчитаны ещё для прежнего текста. `None` - ничего не
    /// изменилось.
    pub(super) fn replace_elsewhere(
        &mut self,
        edits: Vec<(TextPosition, TextPosition, String)>,
    ) -> Option<(usize, f64)> {
        let char_index = |editor: &Self, position| editor.buffer.index(editor.clamp(position));
        let (mut position, mut anchor) = (
            char_index(self, self.caret_position),
            char_index(self, self.anchor),
        );
        // Область просмотра тоже остаётся на своём тексте.
        let (top_position, rows_below) = self.top_anchor();
        let mut top = char_index(self, top_position);
        // Места идут с конца текста к началу, поэтому правка сдвигает только то, что стоит за ней.
        let replaced_ranges: Vec<_> = (edits.iter())
            .map(|(start, end, text)| {
                let (start, end) = (char_index(self, *start), char_index(self, *end));
                let end = end.max(start);

                (
                    start,
                    end,
                    self.normalize_line_breaks(text, start..end).chars().count(),
                )
            })
            .collect();
        if !self.replace(edits) {
            return None;
        }
        for (start, end, inserted_len) in replaced_ranges {
            // Вставленное вплотную за выделением в него не попадает.
            let selection_end = (position != anchor).then(|| position.max(anchor));
            for index in [&mut position, &mut anchor, &mut top] {
                let is_kept = start == end && selection_end == Some(*index) && *index == start;
                if is_kept {
                    continue;
                }
                if *index >= end {
                    *index = *index - (end - start) + inserted_len;
                } else if *index > start {
                    *index = start;
                }
            }
        }
        (self.caret_position, self.anchor) =
            (self.buffer.position(position), self.buffer.position(anchor));

        Some((top, rows_below))
    }

    /// Готовит `text` к вставке на место `range`: приводит переводы строк к принятому в файле, а на
    /// краях дополняет так, чтобы они не слились с одиночным соседним `\r` или `\n`.
    pub(super) fn normalize_line_breaks(&self, text: &str, range: Range<usize>) -> String {
        let mut text = if text.contains('\r') {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.to_owned()
        };
        if self.buffer.line_break != "\n" {
            text = text.replace('\n', self.buffer.line_break);
        }

        self.separate_line_breaks(text, range)
    }

    /// Дополняет вставляемый на место `range` текст так, чтобы `\r` и `\n` на
    /// его краях не слились с одиночным соседним переводом строки.
    pub(super) fn separate_line_breaks(&self, mut text: String, range: Range<usize>) -> String {
        let rope = &self.buffer.text;
        let previous_char = range.start.checked_sub(1).map(|index| rope.char(index));
        let next_char = (range.end < rope.len_chars()).then(|| rope.char(range.end));
        if text.starts_with('\n') && previous_char == Some('\r') {
            text.insert(0, '\r');
        }
        if text.ends_with('\r') && next_char == Some('\n') {
            text.push('\n');
        }

        text
    }

    /// Заменяет символы `range` на `text` и ставит курсор за вставленным. При `is_typed` набранное
    /// подряд продолжает прошлую правку.
    pub(super) fn edit(&mut self, range: Range<usize>, text: &str, is_typed: bool) -> bool {
        if (range.is_empty() && text.is_empty()) || !self.buffer.is_supported {
            return false;
        }
        let removed_text = self.buffer.text.slice(range.clone()).to_string();
        self.buffer.replace(range.clone(), text);
        self.history_size += removed_text.len() + text.len();
        let id = EDITS.fetch_add(1, Ordering::Relaxed) + 1;
        match self.undo.last_mut() {
            // Прошлая правка тоже была набором, и с тех пор ни одна команда не двигала курсор:
            // новый текст продолжает её.
            Some(last) if is_typed && self.is_typing => {
                debug_assert!(removed_text.is_empty());
                let last = Arc::make_mut(last);
                last.inserted_text.push_str(text);
                last.id = id;
            }
            _ => self.undo.push(Arc::new(Edit {
                id,
                start: range.start,
                removed_text,
                inserted_text: text.to_owned(),
                position: self.caret_position,
                anchor: self.anchor,
                other_carets: Vec::new(),
                undone_with_previous: false,
            })),
        }
        self.forget_redo();
        self.collapse_to(range.start + text.chars().count());

        true
    }

    /// Набирает парный символ. Открывающая скобка или кавычка дописывает закрывающую, выделение
    /// оборачивается ими, а закрывающий символ перед таким же просто перешагивается. `None` -
    /// символ не парный или пара здесь не нужна: он набирается как обычный.
    pub(super) fn type_paired(&mut self, text: &str) -> Option<bool> {
        let mut chars = text.chars();
        let (Some(typed_char), None) = (chars.next(), chars.next()) else {
            return None;
        };
        let (index, rope) = (self.buffer.index(self.caret_position), &self.buffer.text);
        let next_char = (index < rope.len_chars()).then(|| rope.char(index));
        let previous_char = index.checked_sub(1).map(|index| rope.char(index));
        let closing_bracket = PAIRS
            .iter()
            .find(|(open, _)| *open == typed_char)
            .map(|(_, close)| *close);
        let is_quote = QUOTES.contains(&typed_char);
        if let Some((start, end)) = self
            .selection()
            .filter(|_| closing_bracket.is_some() || is_quote)
        {
            // Символы встают по краям выделения, а сам текст остаётся выделенным.
            let close = closing_bracket.unwrap_or(typed_char);
            let range = self.selected();
            let selected_text = rope.slice(range.clone()).to_string();
            self.edit(range, &format!("{typed_char}{selected_text}{close}"), false);
            let shift_column = |position: TextPosition, offset: usize| TextPosition {
                column: position.column + offset,
                ..position
            };
            let is_one_line = start.line == end.line;
            (self.anchor, self.caret_position) = (
                shift_column(start, 1),
                shift_column(end, usize::from(is_one_line)),
            );
            self.goal_column = self.caret_position.column;

            return Some(true);
        }
        if next_char == Some(typed_char)
            && (is_quote || PAIRS.iter().any(|(_, close)| *close == typed_char))
        {
            let position = TextPosition {
                column: self.caret_position.column + 1,
                ..self.caret_position
            };

            return Some(self.place_caret(position, false, false));
        }
        // Пара нужна, только если дальше пусто, пробел или закрывающий символ: перед словом скобка
        // набирается одна. Кавычка после буквы - это апостроф, а после `&` и `<` - время жизни в
        // Rust.
        let can_pair = next_char
            .is_none_or(|next_char| next_char.is_whitespace() || ")]};,".contains(next_char));
        let close = match (closing_bracket, is_quote) {
            (Some(close), _) if can_pair => close,
            (None, true)
                if can_pair
                    && !previous_char.is_some_and(|previous_char| {
                        previous_char.is_alphanumeric() || "&<\\".contains(previous_char)
                    }) =>
            {
                typed_char
            }
            _ => return None,
        };
        self.edit(index..index, &format!("{typed_char}{close}"), false);
        self.collapse_to(index + 1);

        Some(true)
    }

    /// Стоит ли курсор без выделения между открывающим и закрывающим символом одной пары
    /// скобок, а при `quotes` - и между двумя одинаковыми кавычками.
    fn between_pair(&self, quotes: bool) -> bool {
        let (index, rope) = (self.buffer.index(self.caret_position), &self.buffer.text);
        let (Some(previous_char), true) = (
            index.checked_sub(1),
            self.selection().is_none() && index < rope.len_chars(),
        ) else {
            return false;
        };
        let (open, close) = (rope.char(previous_char), rope.char(index));

        PAIRS.contains(&(open, close)) || (quotes && QUOTES.contains(&open) && open == close)
    }
}

/// Открывающие и закрывающие скобки. Набор открывающего символа дописывает закрывающий, и так же
/// дописываются кавычки `QUOTES`.
const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
const QUOTES: [char; 3] = ['"', '\'', '`'];

#[cfg(test)]
mod tests {

    /// Выше верха экрана строка с переносом стала короче и заняла меньше рядов: верх остаётся на
    /// своём тексте.
    #[test]
    fn amend_above_the_view_keeps_it_when_rows_are_wrapped() {
        let long_line = "слово ".repeat(10);
        let rest: String = (0..20).map(|line| format!("строка {line}\n")).collect();
        let mut editor = Editor::new(buffer("amend-wrap", format!("{long_line}\n{rest}")));
        editor.apply(Command::Wrap(20));
        let row = editor.row_of(8);
        editor.apply(Command::Scroll(row as f64));
        let (start, end) = (
            TextPosition { line: 0, column: 0 },
            TextPosition {
                line: 0,
                column: 55,
            },
        );
        assert!(editor.apply(Command::ReplaceElsewhere(vec![(start, end, String::new())])));
        assert_eq!(editor.top(), editor.row_of(8) as f64);
    }

    #[test]
    fn amend_keeps_the_cursor_selection_and_view_on_their_text() {
        let mut editor = Editor::new(buffer("amend", "<?php\n\nclass A {}\n$b = new B();\n"));
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 3, column: 9 },
            select: false,
        });
        editor.apply(Command::SetCaret {
            caret_position: TextPosition {
                line: 3,
                column: 12,
            },
            select: true,
        });
        editor.apply(Command::Scroll(2.0));
        let edits = vec![(
            TextPosition { line: 1, column: 0 },
            TextPosition { line: 1, column: 0 },
            "use X\\B;\n".into(),
        )];
        assert!(editor.apply(Command::ReplaceElsewhere(edits)));
        assert_eq!(
            text(&editor),
            "<?php\nuse X\\B;\n\nclass A {}\n$b = new B();\n"
        );
        assert_eq!(
            editor.caret_position(),
            TextPosition {
                line: 4,
                column: 12
            }
        );
        assert_eq!(
            editor.selection(),
            Some((
                TextPosition { line: 4, column: 9 },
                TextPosition {
                    line: 4,
                    column: 12
                }
            ))
        );
        assert_eq!(
            editor.top(),
            3.0,
            "область просмотра сдвинулась вместе с текстом"
        );
        // Отмена - одним шагом.
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "<?php\n\nclass A {}\n$b = new B();\n");
    }

    use super::super::Command;
    use super::super::tests::{place, text};
    use super::*;
    use crate::CaretRange;
    use crate::buffer::Buffer;
    use crate::buffer::tests::buffer;
    use crate::{Gap, IndentStyle, IndentationLayer};

    #[test]
    fn every_typed_letter_changes_the_revision() {
        let mut editor = Editor::new(buffer("revision", "x"));
        let first = editor.buffer().revision();
        editor.apply(Command::Type("a".into()));
        let second = editor.buffer().revision();
        editor.apply(Command::Type("b".into()));
        assert!(first != second && second != editor.buffer().revision());
    }

    #[test]
    fn brackets_and_quotes_close_themselves() {
        let mut editor = Editor::new(buffer("pairs", "x"));
        place(&mut editor, 0, 1, false);
        let type_text = |editor: &mut Editor, text: &str| {
            text.chars().for_each(|ch| {
                editor.apply(Command::Type(ch.into()));
            })
        };
        type_text(&mut editor, " f(");
        assert_eq!(
            (text(&editor), editor.caret_position().column),
            ("x f()".into(), 4)
        );
        type_text(&mut editor, "'a");
        assert_eq!(text(&editor), "x f('a')");
        type_text(&mut editor, "')");
        assert_eq!(
            (text(&editor), editor.caret_position().column),
            ("x f('a')".into(), 8)
        );
        // Перед словом скобка одна, после буквы кавычка - апостроф.
        place(&mut editor, 0, 0, false);
        type_text(&mut editor, "(");
        assert_eq!(text(&editor), "(x f('a')");
        place(&mut editor, 0, 2, false);
        type_text(&mut editor, "'");
        assert_eq!(text(&editor), "(x' f('a')");
        // Перевод строки между фигурными скобками раскрывает блок, Backspace в пустой паре
        // удаляет обе скобки, отмена снимает пару одним шагом.
        let mut block = Editor::new(buffer("block", "  if x "));
        place(&mut block, 0, 7, false);
        type_text(&mut block, "{");
        block.apply(Command::NewLine);
        assert_eq!(
            (text(&block), block.caret_position()),
            (
                "  if x {\n      \n  }".into(),
                TextPosition { line: 1, column: 6 }
            )
        );
        block.apply(Command::Undo);
        block.apply(Command::Undo);
        assert_eq!(text(&block), "  if x ");
        // Между кавычками перевод строки обычный.
        type_text(&mut block, "\"");
        block.apply(Command::NewLine);
        assert_eq!(text(&block), "  if x \"\n  \"");
        block.apply(Command::Undo);
        block.apply(Command::Undo);
        type_text(&mut block, "[");
        block.apply(Command::Delete(Motion::Left));
        assert_eq!(text(&block), "  if x ");
        // Выделение оборачивается.
        place(&mut block, 0, 2, false);
        place(&mut block, 0, 4, true);
        type_text(&mut block, "\"");
        assert_eq!(
            (text(&block), block.selected_text().as_deref()),
            ("  \"if\" x ".into(), Some("if"))
        );
    }

    #[test]
    fn typed_text_replaces_the_selection_and_undoes_in_one_step() {
        let mut editor = Editor::new(buffer("type", "раз два три"));
        place(&mut editor, 0, 4, false);
        place(&mut editor, 0, 7, true);
        for ch in ["д", "в", "е"] {
            assert!(editor.apply(Command::Type(ch.into())));
        }

        assert_eq!(text(&editor), "раз две три");
        assert_eq!(editor.caret_position(), TextPosition { line: 0, column: 7 });
        assert!(editor.apply(Command::Undo));
        assert_eq!(text(&editor), "раз два три");
        assert_eq!(
            editor
                .selection()
                .map(|(start, end)| (start.column, end.column)),
            Some((4, 7))
        );
        assert!(editor.apply(Command::Redo));
        assert_eq!(text(&editor), "раз две три");
        assert!(!editor.apply(Command::Redo));
    }

    #[test]
    fn delete_removes_the_selection_or_up_to_the_motion_target() {
        let mut editor = Editor::new(buffer("delete", "первая\nвторая строка\nтретья"));
        place(&mut editor, 1, 0, false);

        assert!(editor.apply(Command::Delete(Motion::Left)));
        assert_eq!(text(&editor), "перваявторая строка\nтретья");
        assert_eq!(editor.caret_position(), TextPosition { line: 0, column: 6 });
        assert!(editor.apply(Command::Delete(Motion::WordRight)));
        assert_eq!(text(&editor), "первая строка\nтретья");
        assert!(editor.apply(Command::Delete(Motion::Right)));
        assert_eq!(text(&editor), "перваястрока\nтретья");
        place(&mut editor, 1, 3, true);
        assert!(editor.apply(Command::Delete(Motion::Left)));
        assert_eq!(text(&editor), "перваятья");
        place(&mut editor, 0, 0, false);
        assert!(!editor.apply(Command::Delete(Motion::Left)));
        for _ in 0..4 {
            editor.apply(Command::Undo);
        }
        assert_eq!(text(&editor), "первая\nвторая строка\nтретья");
    }

    /// Редактор файла `text`, у которого шаг отступа `size` пробелов, а без него - таб.
    fn indented_editor(name: &str, text: &str, size: Option<usize>) -> Editor {
        let mut editor = Editor::new(buffer(name, text));
        let layer = IndentationLayer {
            style: Some(match size {
                Some(_) => IndentStyle::Spaces,
                None => IndentStyle::Tabs,
            }),
            size,
            tab_width: None,
        };
        editor.apply(Command::SetIndentation(layer.resolve()));

        editor
    }

    #[test]
    fn indent_steps_by_the_indentation_of_the_file() {
        for (size, unit) in [(None, "\t"), (Some(2), "  "), (Some(4), "    ")] {
            let mut editor = indented_editor("indent", "\tа\n  б\n", size);
            place(&mut editor, 0, 1, false);
            editor.apply(Command::Indent);
            place(&mut editor, 1, 2, false);
            editor.apply(Command::Indent);
            assert_eq!(text(&editor), format!("\t{unit}а\n  {unit}б\n"));
            let column = 2 + unit.len();
            assert_eq!(editor.caret_position(), TextPosition { line: 1, column });
        }
    }

    #[test]
    fn new_line_after_a_bracket_steps_by_the_indentation_of_the_file() {
        for (size, unit) in [(None, "\t"), (Some(2), "  "), (Some(4), "    ")] {
            let mut editor = indented_editor("open", &format!("{unit}a {{\n"), size);
            let column = unit.len() + 3;
            place(&mut editor, 0, column, false);
            editor.apply(Command::NewLine);
            assert_eq!(text(&editor), format!("{unit}a {{\n{unit}{unit}\n"));

            let mut editor = indented_editor("pair", &format!("{unit}a {{}}\n"), size);
            place(&mut editor, 0, column, false);
            editor.apply(Command::NewLine);
            assert_eq!(
                text(&editor),
                format!("{unit}a {{\n{unit}{unit}\n{unit}}}\n")
            );
            let column = 2 * unit.len();
            assert_eq!(editor.caret_position(), TextPosition { line: 1, column });
        }
    }

    #[test]
    fn new_line_keeps_the_indent_and_the_line_break_of_the_file() {
        let move_to_line_end = Command::Move {
            motion: Motion::LineEnd,
            select: false,
        };
        let mut editor = Editor::new(buffer("newline", "    если {\r\n\tконец"));
        editor.apply(move_to_line_end);
        editor.apply(Command::NewLine);
        // После открывающей скобки - на шаг правее.
        assert_eq!(text(&editor), "    если {\r\n        \r\n\tконец");
        assert_eq!(editor.caret_position(), TextPosition { line: 1, column: 8 });

        // Внутри отступа переносится только его часть слева от курсора.
        place(&mut editor, 0, 2, false);
        editor.apply(Command::NewLine);
        assert_eq!(text(&editor), "  \r\n    если {\r\n        \r\n\tконец");

        // Выделение заменяется переводом строки с отступом его первой строки.
        place(&mut editor, 1, 6, false);
        place(&mut editor, 3, 1, true);
        editor.apply(Command::NewLine);
        assert_eq!(text(&editor), "  \r\n    ес\r\n    конец");
    }

    #[test]
    fn block_with_several_carets_is_duplicated_once() {
        let caret = |line, column| CaretRange {
            anchor: TextPosition { line, column },
            position: TextPosition { line, column },
        };
        let mut editor = Editor::new(buffer("dup-carets", "раз\nдва\nтри"));
        editor.apply(Command::SetCarets(vec![
            caret(0, 1),
            caret(0, 3),
            caret(2, 0),
        ]));
        editor.apply(Command::Duplicate);
        assert_eq!(text(&editor), "раз\nраз\nдва\nтри\nтри");
        // Выделение обратное: курсор на его первой строке, а второй курсор - на последней.
        let mut editor = Editor::new(buffer("dup-carets", "раз\nдва\nтри"));
        let selection = CaretRange {
            anchor: TextPosition { line: 1, column: 2 },
            position: TextPosition { line: 0, column: 1 },
        };
        editor.apply(Command::SetCarets(vec![caret(1, 3), selection]));
        editor.apply(Command::Duplicate);
        assert_eq!(text(&editor), "раз\nдва\nраз\nдва\nтри");
    }

    #[test]
    fn line_is_duplicated_below() {
        let mut editor = Editor::new(buffer("dup", "раз\nдва\nтри"));
        place(&mut editor, 0, 1, false);
        editor.apply(Command::Duplicate);
        assert_eq!(text(&editor), "раз\nраз\nдва\nтри");
        assert_eq!(editor.caret_position(), TextPosition { line: 1, column: 1 });
        // Строки выделения - целиком, выделение переезжает на копию.
        place(&mut editor, 2, 1, true);
        editor.apply(Command::Duplicate);
        assert_eq!(text(&editor), "раз\nраз\nдва\nраз\nдва\nтри");
        assert_eq!(editor.caret_position(), TextPosition { line: 4, column: 1 });
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "раз\nраз\nдва\nтри");
    }

    #[test]
    fn line_is_cut_and_pasted_above_as_a_whole() {
        let mut editor = Editor::new(buffer("cut", "раз\nдва\nтри"));
        place(&mut editor, 0, 2, false);
        let cut_text = editor.line_text();
        assert_eq!(cut_text, "раз\n");
        editor.apply(Command::CutLine);
        assert_eq!(text(&editor), "два\nтри");
        assert_eq!(editor.caret_position(), TextPosition { line: 0, column: 2 });
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "раз\nдва\nтри");
        assert_eq!(editor.caret_position(), TextPosition { line: 0, column: 2 });
        editor.apply(Command::Redo);
        // Строка вставляется над строкой курсора, а курсор остаётся у своего текста.
        place(&mut editor, 1, 1, false);
        editor.apply(Command::InsertLine(cut_text));
        assert_eq!(text(&editor), "два\nраз\nтри");
        assert_eq!(editor.caret_position(), TextPosition { line: 2, column: 1 });
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "два\nтри");
    }

    #[test]
    fn last_line_is_cut_with_the_line_break_before_it() {
        let mut editor = Editor::new(buffer("cut-last", "а\r\nдлинная"));
        place(&mut editor, 1, 5, false);
        assert_eq!(editor.line_text(), "длинная\r\n");
        editor.apply(Command::CutLine);
        assert_eq!(text(&editor), "а");
        assert_eq!(editor.caret_position(), TextPosition { line: 0, column: 1 });
        // Колонка, к которой стремится курсор, остаётся прежней.
        editor.apply(Command::InsertLine("длинная\n".into()));
        assert_eq!(text(&editor), "длинная\r\nа");
        editor.apply(Command::Move {
            motion: Motion::Lines(-1),
            select: false,
        });
        assert_eq!(editor.caret_position(), TextPosition { line: 0, column: 5 });
        // Единственная строка вырезается целиком, пустой файл не правится.
        let mut editor = Editor::new(buffer("cut-only", "одна"));
        editor.apply(Command::CutLine);
        assert_eq!(text(&editor), "");
        assert!(!editor.apply(Command::CutLine));
    }

    #[test]
    fn lone_carriage_returns_stay_valid_line_breaks() {
        let mut editor = Editor::new(buffer("cr", "а\rX\nб"));
        place(&mut editor, 1, 0, false);
        editor.apply(Command::NewLine);
        assert_eq!(text(&editor), "а\r\rX\nб");

        // Удаление X сливает `\r` и `\n` в один перевод строки: курсор встаёт в конец строки перед
        // ним.
        place(&mut editor, 2, 1, false);
        editor.apply(Command::Delete(Motion::Left));
        assert_eq!(text(&editor), "а\r\r\nб");
        assert_eq!(editor.caret_position(), TextPosition { line: 1, column: 0 });
        for (motion, line) in [
            (Motion::WordLeft, 0),
            (Motion::WordRight, 1),
            (Motion::Left, 0),
            (Motion::Right, 1),
        ] {
            editor.apply(Command::Move {
                motion,
                select: false,
            });
            assert_eq!(editor.caret_position().line, line, "{motion:?}");
        }
        editor.apply(Command::Delete(Motion::WordRight));
        editor.apply(Command::Undo);
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "а\r\rX\nб");
        editor.apply(Command::Redo);
        assert_eq!(text(&editor), "а\r\r\nб");
    }

    #[test]
    fn inserted_text_takes_the_line_break_of_the_file() {
        let pasted = "раз\r\nдва\rтри\nчетыре";
        for (name, file, expected) in [
            ("paste-lf", "x\ny", "раз\nдва\nтри\nчетыреx\ny"),
            ("paste-crlf", "x\r\ny", "раз\r\nдва\r\nтри\r\nчетыреx\r\ny"),
            ("paste-cr", "x\ry", "раз\rдва\rтри\rчетыреx\ry"),
        ] {
            let mut editor = Editor::new(buffer(name, file));
            editor.apply(Command::Insert(pasted.into()));

            assert_eq!(text(&editor), expected);
            assert_eq!(editor.caret_position(), TextPosition { line: 3, column: 6 });
            editor.apply(Command::Undo);
            assert_eq!(text(&editor), file);
        }
    }

    #[test]
    fn inserted_line_breaks_do_not_merge_with_lone_neighbours() {
        let mut editor = Editor::new(buffer("paste-mixed", "а\nб\rв"));
        place(&mut editor, 2, 0, false);
        editor.apply(Command::Insert("\nx".into()));
        assert_eq!(text(&editor), "а\nб\r\r\nxв");

        let mut editor = Editor::new(buffer("paste-mixed-cr", "а\rб\nв"));
        place(&mut editor, 1, 1, false);
        editor.apply(Command::Insert("x\n".into()));
        assert_eq!(text(&editor), "а\rбx\r\n\nв");
    }

    #[test]
    fn new_line_does_not_merge_with_a_lone_neighbour_break() {
        let mut editor = Editor::new(buffer("mixed", "а\nб\rв"));
        place(&mut editor, 2, 0, false);
        editor.apply(Command::NewLine);
        assert_eq!(text(&editor), "а\nб\r\r\nв");
        assert_eq!(editor.caret_position(), TextPosition { line: 3, column: 0 });
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "а\nб\rв");

        let mut editor = Editor::new(buffer("mixed-cr", "а\rб\nв"));
        place(&mut editor, 1, 1, false);
        editor.apply(Command::NewLine);
        assert_eq!(text(&editor), "а\rб\r\n\nв");
        assert_eq!(editor.caret_position(), TextPosition { line: 2, column: 0 });
    }

    #[test]
    fn unsupported_file_is_never_edited() {
        let path = std::env::temp_dir().join(format!("pepe-core-{}-opaque", std::process::id()));
        std::fs::write(&path, [0x00, 0xff]).unwrap();
        let mut editor = Editor::new(Buffer::open(&path).unwrap());
        std::fs::remove_file(&path).unwrap();

        assert!(!editor.apply(Command::Type("а".into())));
        assert!(!editor.apply(Command::Insert("а\nб".into())));
        assert!(!editor.apply(Command::NewLine));
        // Парные символы и кавычки тоже: курсор не уходит за конец пустого текста.
        for opening_char in ["(", "[", "{", "\"", "'", "`"] {
            assert!(!editor.apply(Command::Type(opening_char.into())));
        }
        assert!(!editor.apply(Command::Duplicate));
        assert!(!editor.is_dirty());
        assert_eq!(editor.buffer().line_len(0), 0);
    }

    #[test]
    fn edit_keeps_the_view_inside_the_file() {
        let mut editor = Editor::new(buffer("shrink", "а\nб\nв\nг"));
        editor.apply(Command::Scroll(3.0));
        editor.apply(Command::SelectAll);
        editor.apply(Command::Type("я".into()));

        assert_eq!(editor.top(), 0.0);
    }

    /// Одиночные `\r` и `\n` по краям убранного остаются двумя переводами строки, а вставленное под
    /// одиночным `\r` с ним не сливается.
    #[test]
    fn duplicate_and_removal_do_not_merge_lone_line_breaks() {
        let run = |file_text: &str, (line, column), command| {
            let mut editor = Editor::new(buffer("lone-breaks", file_text));
            place(&mut editor, line, column, false);
            assert!(editor.apply(command), "{file_text:?}");
            let caret_position = editor.caret_position();
            let result = text(&editor);
            editor.apply(Command::Undo);
            assert_eq!(text(&editor), file_text);

            (result, (caret_position.line, caret_position.column))
        };
        let duplicated = run("a\nb\r", (2, 0), Command::Duplicate);
        assert_eq!(duplicated, ("a\nb\r\r\n".to_owned(), (3, 0)));
        let cut = run("a\rb\n\nc", (1, 1), Command::CutLine);
        assert_eq!(cut, ("a\r\n\nc".to_owned(), (1, 0)));
        let mut editor = Editor::new(buffer("lone-indent", "a\r  \nc"));
        place(&mut editor, 1, 2, false);
        assert!(editor.apply(Command::Unindent));
        assert_eq!(text(&editor), "a\r\n\nc");
        assert_eq!(editor.caret_position(), TextPosition { line: 1, column: 0 });
    }

    /// Верх экрана стоит внутри высокой строки: правка выше него ряда не меняет.
    #[test]
    fn amend_above_the_view_keeps_its_row_in_a_tall_line() {
        let mut editor = Editor::new(buffer("amend-tall", "0\n1\n2\n3\n4\n5"));
        editor.apply(Command::FoldTall {
            head: 1,
            last: 3,
            rows: 4,
        });
        editor.apply(Command::Scroll(3.5));
        let start = TextPosition { line: 0, column: 0 };
        let edits = vec![(start, start, "new\n".to_owned())];
        assert!(editor.apply(Command::ReplaceElsewhere(edits)));
        assert_eq!(editor.top(), 4.5);
    }

    /// Верх экрана стоит на пустых рядах под перенесённой строкой: правка самой строки меняет число
    /// её рядов, а верх остаётся на тех же пустых.
    #[test]
    fn amend_keeps_the_view_on_empty_rows_under_the_amended_line() {
        let mut editor = Editor::new(buffer("amend-gap", "aaaa bbbb cccc\nx"));
        editor.apply(Command::Wrap(5));
        let gap = Gap {
            next_line: 1,
            rows: 6,
        };
        editor.apply(Command::Gaps(vec![gap]));
        let old_breaks = editor.breaks(0).len();
        editor.apply(Command::Scroll(old_breaks as f64 + 3.5));
        let (start, end) = (
            TextPosition { line: 0, column: 0 },
            TextPosition { line: 0, column: 5 },
        );
        assert!(editor.apply(Command::ReplaceElsewhere(vec![(start, end, String::new())])));
        let breaks = editor.breaks(0).len();
        assert!(breaks < old_breaks, "{breaks}");
        assert_eq!(editor.top(), breaks as f64 + 3.5);
    }
}
