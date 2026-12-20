//! Замечания для показа: подчёркивания, отметки у полосы, файлы с замечаниями, места сервера
//! в символах.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use pepe_core::{Cursor, Snapshot};
use pepe_ui::draw::base::Start;

use super::Problem;
use crate::lsp;

/// Места ошибок файла для отрисовки: строка, начало и конец в символах, ошибка ли это.
pub type Underlines = Arc<Vec<(usize, usize, usize, bool)>>;

/// Строки начал замечаний: отметки у полосы прокрутки.
pub type ProblemLines = Arc<Vec<Start>>;

/// Место `at` (строка и позиция в единицах UTF-16) текста `snapshot` в символах; строки
/// текста `lines` читаются по разу.
pub fn chars(snapshot: &Snapshot, at: Cursor, lines: &mut HashMap<usize, String>) -> Cursor {
    if at.line >= snapshot.line_count() {
        return at;
    }
    let line = lines
        .entry(at.line)
        .or_insert_with(|| snapshot.line(at.line));

    Cursor {
        line: at.line,
        column: lsp::column(line, at.column),
    }
}

/// Строки начал замечаний `problems`, не дальше последней строки `last`, по одной на строку:
/// ошибка ли среди них есть и их тексты, ошибки первыми.
pub fn starts(problems: &[Problem], last: usize) -> ProblemLines {
    let mut sorted: Vec<&Problem> = problems.iter().collect();
    sorted.sort_by_key(|problem| (problem.start.line.min(last), !problem.error));
    let starts = sorted.chunk_by(|a, b| a.start.line.min(last) == b.start.line.min(last));
    let starts = starts.map(|line| {
        let texts: Vec<&str> = line
            .iter()
            .map(|problem| problem.message.as_str())
            .collect();
        Start {
            line: line[0].start.line.min(last),
            error: line[0].error,
            text: texts.join(" · ").into(),
        }
    });

    Arc::new(starts.collect())
}

/// Ячейка `at` под подчёркиванием места: то же правило, что в `underlines`.
pub fn covers(problem: &Problem, at: Cursor) -> bool {
    let (start, end) = (problem.start, problem.end);
    let from = if at.line == start.line {
        start.column
    } else {
        0
    };
    let to = end.column.max(from.saturating_add(1));

    (start.line, start.column) <= (at.line, at.column)
        && (at.line < end.line || (at.line == end.line && at.column < to))
}

/// Места ошибок `problems` файла для отрисовки: строка, начало и конец в символах и
/// ошибка ли это; по порядку строк. Сервер может указать конец "до конца файла" огромным
/// числом: строки берутся не дальше последней `last`.
pub fn underlines(problems: &[Problem], last: usize) -> Underlines {
    let mut lines = Vec::new();
    for problem in problems {
        let (start, end) = (problem.start, problem.end);
        for line in start.line.min(last)..=end.line.min(last) {
            let from = if line == start.line { start.column } else { 0 };
            let to = if line == end.line {
                end.column
            } else {
                usize::MAX
            };
            // Пустое место ошибки (пропущен знак) подчёркивается на ширину символа.
            lines.push((line, from, to.max(from.saturating_add(1)), problem.error));
        }
    }
    lines.sort_by_key(|line| line.0);

    Arc::new(lines)
}

/// Худший уровень замечаний: `true` - есть ошибка, иначе одни предупреждения.
pub fn has_error(problems: &[Problem]) -> bool {
    problems.iter().any(|problem| problem.error)
}

/// Файлы с замечаниями по порядку путей и есть ли среди замечаний ошибка.
pub fn flagged(problems: &HashMap<PathBuf, Vec<Problem>>) -> Vec<(PathBuf, bool)> {
    let mut flagged: Vec<_> = (problems.iter())
        .map(|(file, list)| (file.clone(), has_error(list)))
        .collect();
    flagged.sort_unstable();

    flagged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(line: usize) -> Problem {
        Problem {
            start: Cursor { line, column: 0 },
            end: Cursor { line, column: 1 },
            error: true,
            message: String::new(),
            code: None,
        }
    }

    #[test]
    fn tip_covers_only_the_underlined_cells() {
        let at = |line, column| Cursor { line, column };
        let problem = |start, end| Problem {
            start,
            end,
            ..error(0)
        };
        let wide = problem(at(1, 40), at(3, 2));
        assert!(covers(&wide, at(1, 40)));
        assert!(!covers(&wide, at(1, 39)));
        assert!(covers(&wide, at(2, 0)));
        assert!(covers(&wide, at(3, 1)));
        assert!(!covers(&wide, at(3, 2)));
        assert!(!covers(&wide, at(3, 40)));
        let empty = problem(at(0, 5), at(0, 5));
        assert!(covers(&empty, at(0, 5)));
        assert!(!covers(&empty, at(0, 6)));
        let to_start = problem(at(0, 5), at(1, 0));
        assert!(covers(&to_start, at(1, 0)));
        assert!(!covers(&to_start, at(1, 1)));
    }

    #[test]
    fn problem_over_several_lines_is_underlined_on_each() {
        let at = |line, column| Cursor { line, column };
        let problem = Problem {
            start: at(1, 4),
            end: at(3, 2),
            ..error(0)
        };
        let empty = Problem {
            start: at(5, 7),
            end: at(5, 7),
            error: false,
            ..error(0)
        };
        let problems = [empty, problem];
        assert_eq!(
            *underlines(&problems, 10),
            [
                (1, 4, usize::MAX, true),
                (2, 0, usize::MAX, true),
                (3, 0, 2, true),
                (5, 7, 8, false)
            ]
        );
        let far = Problem {
            start: at(1, 0),
            end: at(1 << 24, 1 << 24),
            ..error(0)
        };
        assert_eq!(underlines(std::slice::from_ref(&far), 2).len(), 2);
        // Отметка у полосы - одна на строку, по началу замечаний; ошибки первыми.
        let warning = Problem {
            error: false,
            message: "вторая".into(),
            ..far.clone()
        };
        let far = Problem {
            message: "первая".into(),
            ..far
        };
        let start = Start {
            line: 1,
            error: true,
            text: "первая · первая · вторая".into(),
        };
        assert_eq!(*starts(&[warning, far.clone(), far], 2), [start]);
    }
}
