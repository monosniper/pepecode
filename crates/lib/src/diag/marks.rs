//! Готовит замечания к показу: подчёркивания в тексте и отметки у полосы прокрутки; переводит
//! позиции сервера в символы.

use std::{collections::HashMap, sync::Arc};

use pepe_core::{Snapshot, TextPosition};
use pepe_ui::draw::ProblemLine;

use super::Problem;
use crate::lsp;

/// Подчёркивания файла: строка, начало и конец в символах, ошибка ли это.
pub type Underlines = Arc<Vec<(usize, usize, usize, bool)>>;

/// Строки, в которых начинаются замечания: для отметок у полосы прокрутки.
pub type ProblemLines = Arc<Vec<ProblemLine>>;

/// Переводит `position` в тексте `snapshot` из единиц UTF-16 в символы. Прочитанные строки
/// запоминаются в `lines`, чтобы не читать их повторно.
pub fn chars(
    snapshot: &Snapshot,
    position: TextPosition,
    lines: &mut HashMap<usize, String>,
) -> TextPosition {
    if position.line >= snapshot.line_count() {
        return position;
    }
    let line = lines
        .entry(position.line)
        .or_insert_with(|| snapshot.line(position.line));

    TextPosition {
        line: position.line,
        column: lsp::column(line, position.column),
    }
}

/// Отметки замечаний `problems`, по одной на строку: есть ли среди начатых в ней замечаний ошибка и
/// их тексты, ошибки первыми. Замечание за последней строкой `last` относится к ней.
pub fn starts(problems: &[Problem], last: usize) -> ProblemLines {
    let mut sorted_problems: Vec<&Problem> = problems.iter().collect();
    sorted_problems.sort_by_key(|problem| (problem.start.line.min(last), !problem.is_error));
    let line_groups =
        sorted_problems.chunk_by(|a, b| a.start.line.min(last) == b.start.line.min(last));
    let problem_lines = line_groups.map(|group| {
        let texts: Vec<&str> = group
            .iter()
            .map(|problem| problem.message.as_str())
            .collect();
        ProblemLine {
            line: group[0].start.line.min(last),
            is_error: group[0].is_error,
            text: texts.join(" · ").into(),
        }
    });

    Arc::new(problem_lines.collect())
}

/// Стоит ли `position` под подчёркиванием замечания; правило и последняя строка `last` те же, что в
/// `underlines`.
pub fn covers(problem: &Problem, position: TextPosition, last: usize) -> bool {
    let on_line = |at: TextPosition| TextPosition {
        line: at.line.min(last),
        ..at
    };
    let (start, end) = (on_line(problem.start), on_line(problem.end));
    let start_column = if position.line == start.line {
        start.column
    } else {
        0
    };
    let end_column = end.column.max(start_column.saturating_add(1));

    (start.line, start.column) <= (position.line, position.column)
        && (position.line < end.line || (position.line == end.line && position.column < end_column))
}

/// Подчёркивания замечаний `problems` по порядку строк. Сервер может указать конец "до конца файла"
/// огромным числом, поэтому строки берутся не дальше последней `last`.
pub fn underlines(problems: &[Problem], last: usize) -> Underlines {
    let mut lines = Vec::new();
    for problem in problems {
        let (start, end) = (problem.start, problem.end);
        for line in start.line.min(last)..=end.line.min(last) {
            let start_column = if line == start.line { start.column } else { 0 };
            let end_column = if line == end.line {
                end.column
            } else {
                usize::MAX
            };
            // Замечание нулевой ширины (пропущен символ) подчёркивается на ширину символа.
            lines.push((
                line,
                start_column,
                end_column.max(start_column.saturating_add(1)),
                problem.is_error,
            ));
        }
    }
    lines.sort_by_key(|line| line.0);

    Arc::new(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(line: usize) -> Problem {
        Problem {
            start: TextPosition { line, column: 0 },
            end: TextPosition { line, column: 1 },
            is_error: true,
            message: String::new(),
            diagnostic: None,
        }
    }

    #[test]
    fn tip_covers_only_the_underlined_cells() {
        let position = |line, column| TextPosition { line, column };
        let covers = |problem: &Problem, at| covers(problem, at, 9);
        let problem = |start, end| Problem {
            start,
            end,
            ..error(0)
        };
        // Строк в тексте стало меньше: подчёркнута последняя.
        let beyond_the_end = problem(position(12, 1), position(12, 4));
        assert_eq!(underlines(std::slice::from_ref(&beyond_the_end), 9)[0].0, 9);
        assert!(covers(&beyond_the_end, position(9, 2)));
        assert!(!covers(&beyond_the_end, position(9, 4)));
        let multiline = problem(position(1, 40), position(3, 2));
        assert!(covers(&multiline, position(1, 40)));
        assert!(!covers(&multiline, position(1, 39)));
        assert!(covers(&multiline, position(2, 0)));
        assert!(covers(&multiline, position(3, 1)));
        assert!(!covers(&multiline, position(3, 2)));
        assert!(!covers(&multiline, position(3, 40)));
        let empty = problem(position(0, 5), position(0, 5));
        assert!(covers(&empty, position(0, 5)));
        assert!(!covers(&empty, position(0, 6)));
        let to_line_start = problem(position(0, 5), position(1, 0));
        assert!(covers(&to_line_start, position(1, 0)));
        assert!(!covers(&to_line_start, position(1, 1)));
    }

    #[test]
    fn problem_over_several_lines_is_underlined_on_each() {
        let position = |line, column| TextPosition { line, column };
        let problem = Problem {
            start: position(1, 4),
            end: position(3, 2),
            ..error(0)
        };
        let empty = Problem {
            start: position(5, 7),
            end: position(5, 7),
            is_error: false,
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
        let endless = Problem {
            start: position(1, 0),
            end: position(1 << 24, 1 << 24),
            ..error(0)
        };
        assert_eq!(underlines(std::slice::from_ref(&endless), 2).len(), 2);
        // На строку приходится одна отметка - по началу замечаний, ошибки первыми.
        let warning = Problem {
            is_error: false,
            message: "вторая".into(),
            ..endless.clone()
        };
        let endless = Problem {
            message: "первая".into(),
            ..endless
        };
        let start = ProblemLine {
            line: 1,
            is_error: true,
            text: "первая · первая · вторая".into(),
        };
        assert_eq!(*starts(&[warning, endless.clone(), endless], 2), [start]);
    }
}
