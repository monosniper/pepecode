//! Поиск в тексте: берёт искомое из выделенного, выбирает ближайшее вхождение и готовит замены
//! в строке.

use pepe_core::{Query, Snapshot, TextPosition};

/// Выделенное длиннее искомым не становится.
const MAX_SELECTED_CHARS: usize = 1000;

/// Выделенный `selection` текст `snapshot`, если он в одну строку и не длиннее `MAX_SELECTED_CHARS`.
pub fn selected_line(
    selection: Option<(TextPosition, TextPosition)>,
    snapshot: &Snapshot,
) -> Option<String> {
    let (start, end) = selection?;
    if start.line != end.line || end.column - start.column > MAX_SELECTED_CHARS {
        return None;
    }
    let line = snapshot.line(start.line);

    Some(
        line.chars()
            .skip(start.column)
            .take(end.column - start.column)
            .collect(),
    )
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
    use pepe_core::Buffer;

    use super::*;
    use crate::infra::util::TempDir;

    #[test]
    fn only_a_short_selection_in_one_line_is_searched() {
        let directory = TempDir::new("selected-line");
        let path = directory.join("a.txt");
        let long_line = "x".repeat(2 * MAX_SELECTED_CHARS);
        std::fs::write(&path, format!("раз два\n{long_line}")).unwrap();
        let snapshot = Buffer::open(&path).unwrap().snapshot();
        let selected = |start: (usize, usize), end: (usize, usize)| {
            let position = |(line, column)| TextPosition { line, column };

            selected_line(Some((position(start), position(end))), &snapshot)
        };
        assert_eq!(selected((0, 4), (0, 7)).as_deref(), Some("два"));
        assert_eq!(selected((0, 4), (1, 2)), None);
        let longest = selected((1, 1), (1, 1 + MAX_SELECTED_CHARS)).unwrap();
        assert_eq!(longest.chars().count(), MAX_SELECTED_CHARS);
        assert_eq!(selected((1, 0), (1, 1 + MAX_SELECTED_CHARS)), None);
        assert_eq!(selected_line(None, &snapshot), None);
    }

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
