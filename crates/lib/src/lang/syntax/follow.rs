//! Места в тексте вслед за правками: строка и место (строка, столбец) после правок
//! `pepe_core::Change`.

/// Строка `line` после правок `moves`: до начала правки - на месте, после её конца - вслед за
/// ним; `None` - начало строки заменено.
pub fn moved_line(line: usize, moves: &[pepe_core::Change]) -> Option<usize> {
    moves.iter().try_fold(line, |line, change| {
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

/// Место `at` (строка и столбец в единицах `unit`) после правок `moves`: до начала правки - на
/// месте, с её конца - вслед за ним, внутри неё - в конце вставленного. `false` - место было
/// внутри заменённого текста.
pub fn moved(
    at: (usize, usize),
    moves: &[pepe_core::Change],
    unit: fn(&pepe_core::Spot) -> usize,
) -> ((usize, usize), bool) {
    moves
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
