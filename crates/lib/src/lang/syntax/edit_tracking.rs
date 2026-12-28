//! Сдвигает вслед за правками `pepe_core::TextChange` то, что уже известно о тексте: номера строк
//! и места, цвета, токены сервера, свёртки и имена интерфейсов.

use pepe_ui::{
    semantic::{FileTokens, Token},
    syntax::LineSpans,
};

use super::{CharPosition, FileHighlight, Folds, InterfaceNames};

/// Номер строки `line` после правок `changes`. Строка до правки остаётся на месте, строка после
/// правки сдвигается вместе с её концом. `None` - правка заменила начало строки.
pub fn moved_line(line: usize, changes: &[pepe_core::TextChange]) -> Option<usize> {
    changes.iter().try_fold(line, |line, change| {
        let (start, old_end, new_end) = (change.start, change.old_end, change.new_end);
        if line < start.line || (line == start.line && start.chars > 0) {
            Some(line)
        } else if line > old_end.line {
            Some(line - old_end.line + new_end.line)
        } else {
            (line == old_end.line).then_some(new_end.line)
        }
    })
}

/// Место `position` (строка и столбец в единицах `unit`) после правок `changes`. Место до правки
/// не меняется, место после неё сдвигается вместе с её концом, а место внутри заменённого текста
/// переходит в конец вставленного: тогда вторым возвращается `false`.
pub fn position_after_edit(
    position: (usize, usize),
    changes: &[pepe_core::TextChange],
    unit: fn(&pepe_core::EditPoint) -> usize,
) -> ((usize, usize), bool) {
    changes
        .iter()
        .fold((position, true), |((line, column), is_kept), change| {
            let (start, old_end, new_end) = (change.start, change.old_end, change.new_end);
            if (line, column) < (start.line, unit(&start)) {
                ((line, column), is_kept)
            } else if (line, column) < (old_end.line, unit(&old_end)) {
                ((new_end.line, unit(&new_end)), false)
            } else if line == old_end.line {
                let column = (column - unit(&old_end)).saturating_add(unit(&new_end));

                ((new_end.line, column), is_kept)
            } else {
                ((line - old_end.line + new_end.line, column), is_kept)
            }
        })
}

/// Участок от `start` до `end` после правок `changes` в единицах `unit`; `None` - начало было
/// внутри заменённого текста.
pub fn moved_span(
    (start, end): (pepe_core::TextPosition, pepe_core::TextPosition),
    changes: &[pepe_core::TextChange],
    unit: fn(&pepe_core::EditPoint) -> usize,
) -> Option<(pepe_core::TextPosition, pepe_core::TextPosition)> {
    let position_after_changes = |position: pepe_core::TextPosition| {
        let ((line, column), is_kept) =
            position_after_edit((position.line, position.column), changes, unit);

        (pepe_core::TextPosition { line, column }, is_kept)
    };
    let ((start, is_kept), (end, _)) = (position_after_changes(start), position_after_changes(end));

    is_kept.then_some((start, end))
}

/// Свёртки после правок `changes`. Свёртка исчезает, если правка заменила начало её первой или
/// последней строки.
pub fn shift_folds(folds: &Folds, changes: &[pepe_core::TextChange]) -> Folds {
    let new_line = |line| moved_line(line, changes);
    let folds = folds.iter().filter_map(|&(head, last)| {
        Some((new_line(head)?, new_line(last)?)).filter(|(head, last)| head < last)
    });

    folds.collect()
}

/// Остаются ли на местах все строки: каждая правка заменила часть одной строки.
pub fn keeps_lines(changes: &[pepe_core::TextChange]) -> bool {
    (changes.iter()).all(|change| {
        change.start.line == change.old_end.line && change.start.line == change.new_end.line
    })
}

/// Стоит ли хоть одно имя на правленой строке. Остальным правки, которые оставляют строки на местах,
/// ничего не меняют.
pub fn has_names_on_edited_lines(
    interface_names: &InterfaceNames,
    changes: &[pepe_core::TextChange],
) -> bool {
    changes.iter().any(|change| {
        let line = change.start.line;

        (interface_names.binary_search_by_key(&line, |position| position.line)).is_ok()
    })
}

/// Имена интерфейсов и методов после правок `changes` без тех, которые правка задела.
pub fn shift_interface_names(
    interface_names: &InterfaceNames,
    changes: &[pepe_core::TextChange],
) -> InterfaceNames {
    let position_after_changes = |position: CharPosition| {
        let ((line, column), is_kept) =
            position_after_edit((position.line, position.column), changes, |point| {
                point.chars
            });

        is_kept.then_some(CharPosition { line, column })
    };

    interface_names
        .iter()
        .filter_map(|&position| position_after_changes(position))
        .collect()
}

/// Сдвигает цвета строк за правкой `change`: текст до и после неё сохраняет цвета, вставленный
/// остаётся без цвета.
pub fn shift_colors(colors: &mut FileHighlight, change: &pepe_core::TextChange) {
    let pepe_core::TextChange {
        start,
        old_end,
        new_end,
        ..
    } = *change;
    if start.line >= colors.len() {
        return;
    }
    let line_spans = |index: usize| colors.get(index).map_or(&[][..], |spans| &spans[..]);
    let start_byte = start.byte as u32;
    let left_spans = (line_spans(start.line).iter())
        .filter(|span| span.0 < start_byte)
        .map(|&(span_start, span_end, class)| (span_start, span_end.min(start_byte), class));
    let (old_end_byte, byte_shift) = (
        old_end.byte as u32,
        new_end.byte as i64 - old_end.byte as i64,
    );
    let shifted_byte = |byte: u32| (byte as i64 + byte_shift) as u32;
    let right_spans = (line_spans(old_end.line).iter())
        .filter(|span| span.1 > old_end_byte)
        .map(|&(span_start, span_end, class)| {
            (
                shifted_byte(span_start.max(old_end_byte)),
                shifted_byte(span_end),
                class,
            )
        });
    let mut new_lines: Vec<LineSpans> = Vec::new();
    if new_end.line == start.line {
        new_lines.push(left_spans.chain(right_spans).collect());
    } else {
        new_lines.push(left_spans.collect());
        new_lines.extend((start.line + 1..new_end.line).map(|_| LineSpans::from([])));
        new_lines.push(right_spans.collect());
    }
    let old_lines = start.line..(old_end.line + 1).min(colors.len());
    colors.replace(old_lines, new_lines);
}

/// Сдвигает токены файла за правкой `change`.
pub fn shift_tokens(tokens: &mut FileTokens, change: &pepe_core::TextChange) {
    let edited_lines = change.start.line..=change.old_end.line;
    tokens.edit(edited_lines, change.new_end.line, |token| {
        shift_token(token, change)
    });
}

/// Токен после правки `change`: токен до неё остаётся на месте, токен после неё сдвигается вместе
/// с её концом. `None` - правка задела токен.
fn shift_token(token: Token, change: &pepe_core::TextChange) -> Option<Token> {
    let pepe_core::TextChange {
        start,
        old_end,
        new_end,
        ..
    } = *change;
    let token_end = token.start + token.length;
    if token.line < start.line || (token.line == start.line && token_end <= start.utf16) {
        return Some(token);
    }
    if token.line > old_end.line {
        let line = token.line - old_end.line + new_end.line;

        return Some(Token { line, ..token });
    }
    (token.line == old_end.line && token.start >= old_end.utf16).then(|| Token {
        line: new_end.line,
        start: token.start - old_end.utf16 + new_end.utf16,
        ..token
    })
}
