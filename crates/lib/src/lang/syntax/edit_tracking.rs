//! Известное о тексте вслед за правками `pepe_core::TextChange`: строка и место (строка, столбец),
//! цвета, токены сервера, свёртки, значки интерфейсов.

use std::sync::Arc;

use pepe_ui::semantic::Token;

use super::{CharPosition, FileHighlight, Folds, InterfaceNames};

/// Строка `line` после правок `changes`: до начала правки - на месте, после её конца - вслед за
/// ним; `None` - начало строки заменено.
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

/// Место `at` (строка и столбец в единицах `unit`) после правок `changes`: до начала правки - на
/// месте, с её конца - вслед за ним, внутри неё - в конце вставленного. `false` - место было
/// внутри заменённого текста.
pub fn position_after_edit(
    at: (usize, usize),
    changes: &[pepe_core::TextChange],
    unit: fn(&pepe_core::EditPoint) -> usize,
) -> ((usize, usize), bool) {
    changes
        .iter()
        .fold((at, true), |((line, column), kept), change| {
            let (start, old_end, new_end) = (change.start, change.old_end, change.new_end);
            if (line, column) < (start.line, unit(&start)) {
                ((line, column), kept)
            } else if (line, column) < (old_end.line, unit(&old_end)) {
                ((new_end.line, unit(&new_end)), false)
            } else if line == old_end.line {
                let column = (column - unit(&old_end)).saturating_add(unit(&new_end));

                ((new_end.line, column), kept)
            } else {
                ((line - old_end.line + new_end.line, column), kept)
            }
        })
}

/// Место от `start` до `end` после правок `changes` в единицах `unit`; `None` - начало было внутри
/// заменённого текста.
pub fn moved_span(
    (start, end): (pepe_core::TextPosition, pepe_core::TextPosition),
    changes: &[pepe_core::TextChange],
    unit: fn(&pepe_core::EditPoint) -> usize,
) -> Option<(pepe_core::TextPosition, pepe_core::TextPosition)> {
    let at = |at: pepe_core::TextPosition| {
        let ((line, column), kept) = position_after_edit((at.line, at.column), changes, unit);

        (pepe_core::TextPosition { line, column }, kept)
    };
    let ((start, kept), (end, _)) = (at(start), at(end));

    kept.then_some((start, end))
}

/// Свёртки после правок `changes`; свёртка, чьё начало или конец строки заменены, снята.
pub fn shift_folds(folds: &Folds, changes: &[pepe_core::TextChange]) -> Folds {
    let line = |line| moved_line(line, changes);
    let folds = folds.iter().filter_map(|&(head, last)| {
        Some((line(head)?, line(last)?)).filter(|(head, last)| head < last)
    });

    folds.collect()
}

/// Имена интерфейсов и методов после правок `changes`; задетое правкой снято.
pub fn shift_interface_names(
    interface_names: &InterfaceNames,
    changes: &[pepe_core::TextChange],
) -> InterfaceNames {
    let place = |place: CharPosition| {
        let ((line, column), kept) =
            position_after_edit((place.line, place.column), changes, |spot| spot.chars);

        kept.then_some(CharPosition { line, column })
    };

    interface_names.iter().filter_map(|&at| place(at)).collect()
}

/// Цвета строк после правки `change`: участки до её начала и после её конца остаются на своём
/// тексте, у вставленного цвета нет.
pub fn shift_colors(colors: &FileHighlight, change: &pepe_core::TextChange) -> FileHighlight {
    let pepe_core::TextChange {
        start,
        old_end,
        new_end,
        ..
    } = *change;
    if start.line >= colors.len() {
        return colors.clone();
    }
    let line = |index: usize| colors.get(index).map_or(&[][..], |spans| &spans[..]);
    let cut = start.byte as u32;
    let head = (line(start.line).iter())
        .filter(|span| span.0 < cut)
        .map(|&(from, to, class)| (from, to.min(cut), class));
    let (end, by) = (
        old_end.byte as u32,
        new_end.byte as i64 - old_end.byte as i64,
    );
    let moved = |at: u32| (at as i64 + by) as u32;
    let tail = (line(old_end.line).iter())
        .filter(|span| span.1 > end)
        .map(|&(from, to, class)| (moved(from.max(end)), moved(to), class));
    let mut out = Vec::with_capacity(colors.len() + new_end.line - start.line);
    out.extend_from_slice(&colors[..start.line]);
    if new_end.line == start.line {
        out.push(head.chain(tail).collect());
    } else {
        out.push(head.collect());
        out.extend((start.line + 1..new_end.line).map(|_| Arc::from([])));
        out.push(tail.collect());
    }
    out.extend_from_slice(colors.get(old_end.line + 1..).unwrap_or_default());

    out
}

/// Токен после правки `change`: до её начала - на месте, после её конца - вслед за ним,
/// задетый правкой - снят.
pub fn shift_token(token: Token, change: &pepe_core::TextChange) -> Option<Token> {
    let pepe_core::TextChange {
        start,
        old_end,
        new_end,
        ..
    } = *change;
    let end = token.start + token.length;
    if token.line < start.line || (token.line == start.line && end <= start.utf16) {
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
