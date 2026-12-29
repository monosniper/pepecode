//! Объединяет замечания серверов и своих проверок к файлу и находит их у строки, символа и курсора.

use std::{collections::HashMap, path::PathBuf};

use pepe_core::{Snapshot, TextPosition};
use pepe_lib::diag::{
    Problem,
    marks::{ProblemLines, Underlines, chars, covers, starts, underlines},
};

use super::view::CheckProblems;
use crate::{
    exec::ViewReader,
    servers::view::{Problems, ProblemsView},
    texts::view::Text,
};

/// Замечания серверов и своих проверок одним списком; места - в символах текста `snapshot`.
pub(super) fn merge_problems(
    server_problems: Option<&ProblemsView>,
    check_problems: Option<&[Problem]>,
    snapshot: &Snapshot,
) -> Vec<Problem> {
    let mut lines = HashMap::new();
    let server_problems = server_problems.into_iter().flat_map(ProblemsView::iter);
    let mut problems: Vec<Problem> = server_problems
        .map(|(start, end, problem)| Problem {
            start: chars(snapshot, start, &mut lines),
            end: chars(snapshot, end, &mut lines),
            ..problem.clone()
        })
        .collect();
    problems.extend(check_problems.into_iter().flatten().cloned());

    problems
}

/// Подчёркивания замечаний `problems` и отметки строк у полосы прокрутки; `last_line` - последняя
/// строка текста.
pub(super) fn marks(problems: &[Problem], last_line: usize) -> (Underlines, ProblemLines) {
    (underlines(problems, last_line), starts(problems, last_line))
}

/// Замечания открытого файла `path` и номер его последней строки.
fn shown_problems(path: &PathBuf, views: &ViewReader) -> Option<(Vec<Problem>, usize)> {
    let text = views.read::<Text>(path)?;
    let check_problems = views
        .read::<CheckProblems>(path)
        .map(|check_problems| &**check_problems);
    let problems = merge_problems(views.read::<Problems>(path), check_problems, &text.snapshot);

    Some((problems, text.snapshot.line_count().saturating_sub(1)))
}

/// Тексты замечаний, накрывающих символ `position`, и есть ли среди них ошибка. За концом строки
/// замечаний нет, но у пустой строки одна ячейка считается: под ней рисуется волна.
pub(super) fn problems_at(
    path: &PathBuf,
    position: TextPosition,
    views: &ViewReader,
) -> Option<(String, bool)> {
    let text = views
        .read::<Text>(path)
        .filter(|it| position.line < it.snapshot.line_count())?;
    let length = text.snapshot.line(position.line).chars().count();
    if position.column >= length.max(1) {
        return None;
    }
    let (problems, _) = shown_problems(path, views)?;
    let covering_problems: Vec<&Problem> = problems
        .iter()
        .filter(|problem| covers(problem, position, text.snapshot.line_count() - 1))
        .collect();
    let texts: Vec<&str> = covering_problems
        .iter()
        .map(|problem| problem.message.as_str())
        .collect();
    // Подсказка красная, как и подчёркивание, если есть хоть одна ошибка.
    let is_error = covering_problems.iter().any(|problem| problem.is_error);

    (!covering_problems.is_empty()).then(|| (texts.join(" · "), is_error))
}

/// Тексты замечаний для отметки строки `line` (ошибки первыми) и есть ли среди них ошибка.
pub(super) fn mark_text(path: &PathBuf, line: usize, views: &ViewReader) -> Option<(String, bool)> {
    let (problems, last_line) = shown_problems(path, views)?;
    let starts = starts(&problems, last_line);
    let start = starts.iter().find(|start| start.line == line)?;

    Some((start.text.to_string(), start.is_error))
}

/// Начало первой ошибки (иначе - предупреждения) на строке `line` файла `path`.
pub(super) fn first_problem(
    path: &PathBuf,
    line: usize,
    views: &ViewReader,
) -> Option<TextPosition> {
    let (problems, last_line) = shown_problems(path, views)?;

    (problems.iter())
        .filter(|problem| problem.start.line.min(last_line) == line)
        .min_by_key(|problem| (!problem.is_error, problem.start.column))
        .map(|problem| problem.start)
}

/// Замечания серверов, накрывающие курсор `caret`; места - в единицах UTF-16, как их прислал
/// сервер. Они передаются серверу в вопросе об исправлениях.
pub(super) fn server_problems_at(
    path: &PathBuf,
    caret: TextPosition,
    views: &ViewReader,
) -> Vec<Problem> {
    let Some((server_problems, text)) = views.read::<Problems>(path).zip(views.read::<Text>(path))
    else {
        return Vec::new();
    };
    let line = match caret.line < text.snapshot.line_count() {
        true => text.snapshot.line(caret.line),
        false => String::new(),
    };
    let column = line.chars().take(caret.column).map(char::len_utf16).sum();
    let caret = TextPosition { column, ..caret };

    (server_problems.iter())
        .filter(|(start, end, _)| *start <= caret && caret <= *end)
        .map(|(start, end, problem)| Problem {
            start,
            end,
            ..problem.clone()
        })
        .collect()
}
