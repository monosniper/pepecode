//! Правка текста: ввод, отступ и новая строка, удаление, замена, парные скобки и кавычки.

use std::{ops::Range, sync::atomic::Ordering};

use super::history::Edit;
use super::{EDITS, Editor, Motion};
use crate::buffer::TextPosition;

impl Editor {
    pub(super) fn append(&mut self, text: &str) -> bool {
        let end = self.buffer.len_chars();
        self.buffer.replace(end..end, text);

        !text.is_empty()
    }

    /// Шаг отступа у строки курсора: им отступает Enter.
    pub fn indent_unit(&self) -> &'static str {
        self.indent(self.caret_position.line, usize::MAX).1
    }

    /// Отступ строки `line` до символа `column` и шаг отступа файла: таб, если в отступе
    /// таб, иначе четыре пробела.
    pub(super) fn indent(&self, line: usize, column: usize) -> (String, &'static str) {
        let indent: String = (self.buffer.content(line).chars())
            .take(column)
            .take_while(|sign| matches!(sign, ' ' | '\t'))
            .collect();
        let step = if indent.contains('\t') { "\t" } else { "    " };

        (indent, step)
    }

    /// Перевод строки вместо выделения, с отступом строки. Между парными скобками блок
    /// раскрывается: курсор - на новой строке на шаг правее, закрывающая скобка - строкой
    /// ниже. После открывающей скобки новая строка - на шаг правее.
    pub(super) fn new_line(&mut self) -> bool {
        let lb = self.buffer.line_break;
        if self.between_pair(false) {
            let line = self.caret_position.line;
            let (indent, step) = self.indent(line, usize::MAX);
            let text = format!("{lb}{indent}{step}{lb}{indent}");
            let range = self.selected();
            let changed = self.edit(
                range.clone(),
                &self.normalize_line_breaks(&text, range),
                false,
            );
            let inside = TextPosition {
                line: line + 1,
                column: indent.chars().count() + step.len(),
            };
            (self.caret_position, self.anchor, self.goal_column) = (inside, inside, inside.column);

            return changed;
        }
        let start = self
            .selection()
            .map_or(self.caret_position, |(start, _)| start);
        let (indent, step) = self.indent(start.line, start.column);
        let before: String = (self.buffer.content(start.line).chars())
            .take(start.column)
            .collect();
        let step = match before.trim_end().ends_with(['{', '(', '[']) {
            true => step,
            false => "",
        };
        let text = format!("{lb}{indent}{step}");
        let range = self.selected();

        self.edit(
            range.clone(),
            &self.normalize_line_breaks(&text, range),
            false,
        )
    }

    /// Копия строки курсора (или строк выделения) ниже; курсор и выделение - на копии.
    pub(super) fn duplicate(&mut self) -> bool {
        let (start, end) = self
            .selection()
            .unwrap_or((self.caret_position, self.caret_position));
        // Выделение до начала строки эту строку не захватывает.
        let last = match end.line > start.line && end.column == 0 {
            true => end.line - 1,
            false => end.line,
        };
        let from = self.buffer.index(TextPosition {
            line: start.line,
            column: 0,
        });
        let to = self.buffer.index(TextPosition {
            line: last,
            column: self.buffer.line_len(last),
        });
        let lines = self.buffer.text.slice(from..to).to_string();
        let text = format!("{}{lines}", self.buffer.line_break);
        let (position, anchor) = (self.caret_position, self.anchor);
        if !self.edit(to..to, &text, false) {
            return false;
        }
        let down = |at: TextPosition| TextPosition {
            line: at.line + last - start.line + 1,
            ..at
        };
        (self.caret_position, self.anchor) = (down(position), down(anchor));
        self.goal_column = self.caret_position.column;

        true
    }

    /// См. `Command::CutLine`.
    pub(super) fn cut_line(&mut self) -> bool {
        let TextPosition { line, column } = self.caret_position;
        let goal = self.row_column(self.caret_position);
        let start = |line| self.buffer.index(TextPosition { line, column: 0 });
        let (range, after) = match (line + 1 < self.buffer.line_count(), line) {
            (true, _) => (start(line)..start(line + 1), line),
            (false, 0) => (0..self.buffer.len_chars(), 0),
            (false, above) => {
                let end = TextPosition {
                    line: above - 1,
                    column: self.len(above - 1),
                };

                (self.buffer.index(end)..self.buffer.len_chars(), above - 1)
            }
        };
        if !self.edit(range, "", false) {
            return false;
        }
        let position = TextPosition {
            line: after,
            column: column.min(self.len(after)),
        };
        (self.caret_position, self.anchor, self.goal_column) = (position, position, goal);

        true
    }

    /// См. `Command::InsertLine`.
    pub(super) fn insert_line(&mut self, text: &str) -> bool {
        let (position, goal, lines) = (
            self.caret_position,
            self.goal_column,
            self.buffer.line_count(),
        );
        let at = self.buffer.index(TextPosition {
            line: position.line,
            column: 0,
        });
        if !self.edit(at..at, &self.normalize_line_breaks(text, at..at), false) {
            return false;
        }
        let position = TextPosition {
            line: position.line + self.buffer.line_count() - lines,
            ..position
        };
        (self.caret_position, self.anchor, self.goal_column) = (position, position, goal);

        true
    }

    /// Удаляет выделение, а без него - текст от курсора до места, куда ведёт `motion`.
    pub(super) fn delete(&mut self, motion: Motion) -> bool {
        let mut range = self.selected();
        // Backspace между пустыми парными скобками удаляет обе.
        if range.is_empty() && matches!(motion, Motion::Left) && self.between_pair(true) {
            return self.edit(range.start - 1..range.start + 1, "", false);
        }
        if range.is_empty() {
            let target = self.buffer.index(self.target(motion, true));
            range = range.start.min(target)..range.start.max(target);
        }

        self.edit(range, "", false)
    }

    /// Правки `edits` одним шагом отмены, см. `Command::Replace`.
    pub(super) fn replace(&mut self, edits: Vec<(TextPosition, TextPosition, String)>) -> bool {
        let mut changed = false;
        for (start, end, text) in edits {
            let start = self.buffer.index(self.clamp(start));
            let range = start..self.buffer.index(self.clamp(end)).max(start);
            if self.edit(
                range.clone(),
                &self.normalize_line_breaks(&text, range),
                false,
            ) {
                if let Some(last) = self.undo.last_mut() {
                    last.undone_with_previous = changed;
                }
                changed = true;
            }
        }

        changed
    }

    /// Правки `edits` в стороне от курсора, см. `Command::ReplaceElsewhere`.
    pub(super) fn replace_elsewhere(
        &mut self,
        edits: Vec<(TextPosition, TextPosition, String)>,
    ) -> bool {
        let at = |editor: &Self, position| editor.buffer.index(editor.clamp(position));
        let (mut position, mut anchor) = (at(self, self.caret_position), at(self, self.anchor));
        // Область просмотра тоже остаётся на своём тексте.
        let (place, part) = self.top_position();
        let mut top = at(self, place);
        // Места идут с конца к началу: сдвиг от правки касается только того, что за ней.
        let shifts: Vec<_> = (edits.iter())
            .map(|(start, end, text)| {
                let (start, end) = (at(self, *start), at(self, *end));
                let end = end.max(start);

                (
                    start,
                    end,
                    self.normalize_line_breaks(text, start..end).chars().count(),
                )
            })
            .collect();
        if !self.replace(edits) {
            return false;
        }
        for (start, end, inserted) in shifts {
            for spot in [&mut position, &mut anchor, &mut top] {
                if *spot >= end {
                    *spot = *spot - (end - start) + inserted;
                } else if *spot > start {
                    *spot = start;
                }
            }
        }
        (self.caret_position, self.anchor) =
            (self.buffer.position(position), self.buffer.position(anchor));
        self.top = self.row_at(self.buffer.position(top)) as f64 + part;

        true
    }

    /// Текст для вставки на место `range`: переводы строк приведены к переводу файла, а на краях
    /// дополнены так, чтобы не слиться с одиночным соседним `\r` или `\n` в один перевод.
    pub(super) fn normalize_line_breaks(&self, text: &str, range: Range<usize>) -> String {
        let rope = &self.buffer.text;
        let before = range.start.checked_sub(1).map(|at| rope.char(at));
        let after = (range.end < rope.len_chars()).then(|| rope.char(range.end));
        let mut text = if text.contains('\r') {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.to_owned()
        };
        if self.buffer.line_break != "\n" {
            text = text.replace('\n', self.buffer.line_break);
        }
        if text.starts_with('\n') && before == Some('\r') {
            text.insert(0, '\r');
        }
        if text.ends_with('\r') && after == Some('\n') {
            text.push('\n');
        }

        text
    }

    /// Заменяет символы `range` на `text` и ставит курсор после вставленного.
    pub(super) fn edit(&mut self, range: Range<usize>, text: &str, typed: bool) -> bool {
        if (range.is_empty() && text.is_empty()) || !self.buffer.supported {
            return false;
        }
        let removed = self.buffer.text.slice(range.clone()).to_string();
        self.buffer.replace(range.clone(), text);
        self.history_size += removed.len() + text.len();
        let id = EDITS.fetch_add(1, Ordering::Relaxed) + 1;
        match self.undo.last_mut() {
            // Набор продолжается с места, где закончилась прошлая правка: между ними не было
            // ни одной команды, двигающей курсор.
            Some(last) if typed && self.typing => {
                debug_assert!(removed.is_empty());
                last.inserted.push_str(text);
                last.id = id;
            }
            _ => self.undo.push(Edit {
                id,
                at: range.start,
                removed,
                inserted: text.to_owned(),
                position: self.caret_position,
                anchor: self.anchor,
                others: Vec::new(),
                undone_with_previous: false,
            }),
        }
        self.forget_redo();
        self.collapse_to(range.start + text.chars().count());

        true
    }

    /// Набор парного символа: открывающая скобка или кавычка дописывает закрывающую, выделение
    /// оборачивается ими, а закрывающий символ перед таким же перешагивается. `None` - набран
    /// не парный символ или пара здесь не нужна: он набирается как обычный.
    pub(super) fn type_paired(&mut self, text: &str) -> Option<bool> {
        let mut signs = text.chars();
        let (Some(sign), None) = (signs.next(), signs.next()) else {
            return None;
        };
        let (at, rope) = (self.buffer.index(self.caret_position), &self.buffer.text);
        let next = (at < rope.len_chars()).then(|| rope.char(at));
        let before = at.checked_sub(1).map(|at| rope.char(at));
        let closer = PAIRS
            .iter()
            .find(|(open, _)| *open == sign)
            .map(|(_, close)| *close);
        let quote = QUOTES.contains(&sign);
        if let Some((start, end)) = self.selection().filter(|_| closer.is_some() || quote) {
            // Выделение оборачивается: внутри остаётся выделенным.
            let close = closer.unwrap_or(sign);
            let range = self.selected();
            let inner = rope.slice(range.clone()).to_string();
            self.edit(range, &format!("{sign}{inner}{close}"), false);
            let shift = |position: TextPosition, by: usize| TextPosition {
                column: position.column + by,
                ..position
            };
            let same = start.line == end.line;
            (self.anchor, self.caret_position) = (shift(start, 1), shift(end, usize::from(same)));
            self.goal_column = self.caret_position.column;

            return Some(true);
        }
        if next == Some(sign) && (quote || PAIRS.iter().any(|(_, close)| *close == sign)) {
            let position = TextPosition {
                column: self.caret_position.column + 1,
                ..self.caret_position
            };

            return Some(self.put(position, false, false));
        }
        // Пара нужна, только если дальше пусто, пробел или закрывающий символ: перед словом
        // скобка набирается одна. Кавычка после буквы - апостроф, после `&` и `<` - время
        // жизни в Rust.
        let free = next.is_none_or(|next| next.is_whitespace() || ")]};,".contains(next));
        let close = match (closer, quote) {
            (Some(close), _) if free => close,
            (None, true)
                if free
                    && !before.is_some_and(|before| {
                        before.is_alphanumeric() || "&<\\".contains(before)
                    }) =>
            {
                sign
            }
            _ => return None,
        };
        self.edit(at..at, &format!("{sign}{close}"), false);
        self.collapse_to(at + 1);

        Some(true)
    }

    /// Стоит ли курсор без выделения между открывающим и закрывающим символом одной пары
    /// скобок, а при `quotes` - и между двумя одинаковыми кавычками.
    fn between_pair(&self, quotes: bool) -> bool {
        let (at, rope) = (self.buffer.index(self.caret_position), &self.buffer.text);
        let (Some(before), true) = (
            at.checked_sub(1),
            self.selection().is_none() && at < rope.len_chars(),
        ) else {
            return false;
        };
        let (open, close) = (rope.char(before), rope.char(at));

        PAIRS.contains(&(open, close)) || (quotes && QUOTES.contains(&open) && open == close)
    }
}

/// Парные скобки и кавычки: набор открывающего символа дописывает закрывающий.
const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
const QUOTES: [char; 3] = ['"', '\'', '`'];

#[cfg(test)]
mod tests {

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
    use crate::buffer::Buffer;
    use crate::buffer::tests::buffer;

    #[test]
    fn indent_unit_follows_the_cursor_line() {
        let mut editor = Editor::new(buffer("indent-unit", "\tif\n    x\n"));
        assert_eq!(editor.indent_unit(), "\t");
        editor.apply(Command::Move {
            motion: Motion::Lines(1),
            select: false,
        });
        assert_eq!(editor.indent_unit(), "    ");
        assert_eq!(editor.buffer().line_break(), "\n");
    }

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
        let typed = |editor: &mut Editor, text: &str| {
            text.chars().for_each(|sign| {
                editor.apply(Command::Type(sign.into()));
            })
        };
        typed(&mut editor, " f(");
        assert_eq!(
            (text(&editor), editor.caret_position().column),
            ("x f()".into(), 4)
        );
        typed(&mut editor, "'a");
        assert_eq!(text(&editor), "x f('a')");
        typed(&mut editor, "')");
        assert_eq!(
            (text(&editor), editor.caret_position().column),
            ("x f('a')".into(), 8)
        );
        // Перед словом скобка одна, после буквы кавычка - апостроф.
        place(&mut editor, 0, 0, false);
        typed(&mut editor, "(");
        assert_eq!(text(&editor), "(x f('a')");
        place(&mut editor, 0, 2, false);
        typed(&mut editor, "'");
        assert_eq!(text(&editor), "(x' f('a')");
        // Перевод строки между фигурными скобками раскрывает блок, Backspace в пустой паре
        // удаляет обе скобки, отмена снимает пару одним шагом.
        let mut block = Editor::new(buffer("block", "  if x "));
        place(&mut block, 0, 7, false);
        typed(&mut block, "{");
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
        typed(&mut block, "\"");
        block.apply(Command::NewLine);
        assert_eq!(text(&block), "  if x \"\n  \"");
        block.apply(Command::Undo);
        block.apply(Command::Undo);
        typed(&mut block, "[");
        block.apply(Command::Delete(Motion::Left));
        assert_eq!(text(&block), "  if x ");
        // Выделение оборачивается.
        place(&mut block, 0, 2, false);
        place(&mut block, 0, 4, true);
        typed(&mut block, "\"");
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

    #[test]
    fn indent_steps_by_the_indent_of_the_line() {
        let mut editor = Editor::new(buffer("indent", "\tа\n  б\n"));
        place(&mut editor, 0, 1, false);
        editor.apply(Command::Indent);
        place(&mut editor, 1, 2, false);
        editor.apply(Command::Indent);
        assert_eq!(text(&editor), "\t\tа\n      б\n");
        assert_eq!(editor.caret_position(), TextPosition { line: 1, column: 6 });
    }

    #[test]
    fn new_line_keeps_the_indent_and_the_line_break_of_the_file() {
        let end = Command::Move {
            motion: Motion::LineEnd,
            select: false,
        };
        let mut editor = Editor::new(buffer("newline", "    если {\r\n\tконец"));
        editor.apply(end);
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
        let cut = editor.line_text();
        assert_eq!(cut, "раз\n");
        editor.apply(Command::CutLine);
        assert_eq!(text(&editor), "два\nтри");
        assert_eq!(editor.caret_position(), TextPosition { line: 0, column: 2 });
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "раз\nдва\nтри");
        assert_eq!(editor.caret_position(), TextPosition { line: 0, column: 2 });
        editor.apply(Command::Redo);
        // Вставка - над строкой курсора, курсор остаётся у своего текста.
        place(&mut editor, 1, 1, false);
        editor.apply(Command::InsertLine(cut));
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
        // Колонка, к которой курсор стремится, остаётся прежней.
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
        for motion in [
            Motion::WordLeft,
            Motion::WordRight,
            Motion::Left,
            Motion::Right,
        ] {
            editor.apply(Command::Move {
                motion,
                select: false,
            });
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
        for sign in ["(", "[", "{", "\"", "'", "`"] {
            assert!(!editor.apply(Command::Type(sign.into())));
        }
        assert!(!editor.apply(Command::Duplicate));
        assert!(!editor.is_dirty());
        assert_eq!(editor.buffer().line_len(0), 0);
    }

    #[test]
    fn appended_text_leaves_cursor_selection_and_history_alone() {
        let mut editor = Editor::new(buffer("append", "раз\nдва"));
        editor.apply(Command::Type("я".into()));
        editor.apply(Command::Saved(editor.state()));
        place(&mut editor, 0, 1, false);
        place(&mut editor, 1, 2, true);
        let selection = editor.selection();

        assert!(editor.apply(Command::Append("\nтри".into())));
        assert_eq!(text(&editor), "яраз\nдва\nтри");
        assert_eq!(editor.selection(), selection);
        assert!(!editor.is_dirty());
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "раз\nдва\nтри");
    }

    #[test]
    fn edit_keeps_the_view_inside_the_file() {
        let mut editor = Editor::new(buffer("shrink", "а\nб\nв\nг"));
        editor.apply(Command::Scroll(3.0));
        editor.apply(Command::SelectAll);
        editor.apply(Command::Type("я".into()));

        assert_eq!(editor.top(), 0.0);
    }
}
