//! Поиск в тексте: искомое из выделенного, ближайшее вхождение, замены строки.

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

/// Номер вхождения для курсора в месте `at` (строка, столбец): ближайшее не раньше него
/// (`step` 0), следующее за ним (1) или предыдущее (-1), по кругу. `found` не пуст.
pub fn next(found: &[(usize, usize, usize)], at: (usize, usize), step: isize) -> usize {
    let count = found.len();
    let ahead = found.partition_point(|&(line, start, _)| (line, start) < at);
    let on = found
        .get(ahead)
        .is_some_and(|&(line, start, _)| (line, start) == at);
    match step {
        1 if on => (ahead + 1) % count,
        -1 => (ahead + count - 1) % count,
        _ => ahead % count,
    }
}

/// Замены вхождений строки `line` текста `snapshot`: места и тексты.
pub fn swaps_in_line(
    snapshot: &Snapshot,
    (query, with): (&Query, &str),
    line: usize,
) -> Vec<(TextPosition, TextPosition, String)> {
    let at = |column| TextPosition { line, column };

    (query.replacements(&snapshot.line(line), with).into_iter())
        .map(|(start, end, swap)| (at(start), at(end), swap))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_steps_over_matches_in_a_circle() {
        let found = [(1, 4, 6), (1, 9, 11), (5, 0, 2)];

        // Ближайшее не раньше курсора; с конца файла - первое.
        assert_eq!(next(&found, (0, 0), 0), 0);
        assert_eq!(next(&found, (1, 4), 0), 0);
        assert_eq!(next(&found, (1, 5), 0), 1);
        assert_eq!(next(&found, (9, 0), 0), 0);
        // Следующее и предыдущее от выделенного вхождения.
        assert_eq!(next(&found, (1, 4), 1), 1);
        assert_eq!(next(&found, (5, 0), 1), 0);
        assert_eq!(next(&found, (1, 4), -1), 2);
        assert_eq!(next(&found, (5, 0), -1), 1);
        // Курсор между вхождениями.
        assert_eq!(next(&found, (3, 0), 1), 2);
        assert_eq!(next(&found, (3, 0), -1), 1);
    }
}
