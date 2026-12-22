//! Поиск в тексте: берёт искомое из выделенного, выбирает ближайшее вхождение и готовит замены
//! в строке.

use pepe_core::{Query, Snapshot, TextPosition};

/// Выделенный `selection` текст `snapshot`, если он в одну строку.
pub fn selected_line(
    selection: Option<(TextPosition, TextPosition)>,
    snapshot: &Snapshot,
) -> Option<String> {
    let (start, end) = selection?;
    let line = snapshot.line(start.line);

    (start.line == end.line)
        .then(|| {
            line.chars()
                .skip(start.column)
                .take(end.column - start.column)
        })
        .map(Iterator::collect)
}

/// Номер вхождения, к которому перейти от курсора в месте `position` (строка, столбец). При `step`
/// 0 это ближайшее вхождение не раньше курсора, при 1 - следующее, при -1 - предыдущее; с конца
/// списка поиск идёт по кругу. `matches` не пуст.
pub fn next(matches: &[(usize, usize, usize)], position: (usize, usize), step: isize) -> usize {
    let count = matches.len();
    let next_index = matches.partition_point(|&(line, start, _)| (line, start) < position);
    let is_on_match = matches
        .get(next_index)
        .is_some_and(|&(line, start, _)| (line, start) == position);
    match step {
        1 if is_on_match => (next_index + 1) % count,
        -1 => (next_index + count - 1) % count,
        _ => next_index % count,
    }
}

/// Замены всех вхождений в строке `line` текста `snapshot`: начало, конец и новый текст каждой.
pub fn swaps_in_line(
    snapshot: &Snapshot,
    (query, template): (&Query, &str),
    line: usize,
) -> Vec<(TextPosition, TextPosition, String)> {
    let position = |column| TextPosition { line, column };

    (query
        .replacements(&snapshot.line(line), template)
        .into_iter())
    .map(|(start, end, replacement)| (position(start), position(end), replacement))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_steps_over_matches_in_a_circle() {
        let matches = [(1, 4, 6), (1, 9, 11), (5, 0, 2)];

        // Ближайшее не раньше курсора; с конца файла - первое.
        assert_eq!(next(&matches, (0, 0), 0), 0);
        assert_eq!(next(&matches, (1, 4), 0), 0);
        assert_eq!(next(&matches, (1, 5), 0), 1);
        assert_eq!(next(&matches, (9, 0), 0), 0);
        // Следующее и предыдущее от выделенного вхождения.
        assert_eq!(next(&matches, (1, 4), 1), 1);
        assert_eq!(next(&matches, (5, 0), 1), 0);
        assert_eq!(next(&matches, (1, 4), -1), 2);
        assert_eq!(next(&matches, (5, 0), -1), 1);
        // Курсор между вхождениями.
        assert_eq!(next(&matches, (3, 0), 1), 2);
        assert_eq!(next(&matches, (3, 0), -1), 1);
    }
}
