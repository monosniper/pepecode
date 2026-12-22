//! Замечания файла для показа: серверов и своих проверок вместе.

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

/// Замечания серверов `served` (места - в символах текста `snapshot`) и своих проверок `own`.
pub(super) fn merge_problems(
    served: Option<&ProblemsView>,
    own: Option<&[Problem]>,
    snapshot: &Snapshot,
) -> Vec<Problem> {
    let mut lines = HashMap::new();
    let served = served.into_iter().flat_map(ProblemsView::iter);
    let mut all: Vec<Problem> = served
        .map(|(start, end, problem)| Problem {
            start: chars(snapshot, start, &mut lines),
            end: chars(snapshot, end, &mut lines),
            ..problem.clone()
        })
        .collect();
    all.extend(own.into_iter().flatten().cloned());

    all
}

/// Подчёркивания и отметки у полосы замечаний `all` текста с последней строкой `last`.
pub(super) fn marks(all: &[Problem], last: usize) -> (Underlines, ProblemLines) {
    (underlines(all, last), starts(all, last))
}

/// Замечания открытого файла `path` для показа.
fn shown_problems(path: &PathBuf, views: &ViewReader) -> Option<(Vec<Problem>, usize)> {
    let text = views.read::<Text>(path)?;
    let own = views.read::<CheckProblems>(path).map(|own| &**own);
    let all = merge_problems(views.read::<Problems>(path), own, &text.snapshot);

    Some((all, text.snapshot.line_count().saturating_sub(1)))
}

/// Тексты замечаний файла `path`, накрывающих символ `spot` не за концом строки (у пустой -
/// одна ячейка: там рисуется волна замечания к ней), и есть ли среди них ошибка.
pub(super) fn problems_at(
    path: &PathBuf,
    spot: TextPosition,
    views: &ViewReader,
) -> Option<(String, bool)> {
    let text = views
        .read::<Text>(path)
        .filter(|it| spot.line < it.snapshot.line_count())?;
    let length = text.snapshot.line(spot.line).chars().count();
    if spot.column >= length.max(1) {
        return None;
    }
    let (all, _) = shown_problems(path, views)?;
    let found: Vec<&Problem> = all.iter().filter(|problem| covers(problem, spot)).collect();
    let texts: Vec<&str> = found
        .iter()
        .map(|problem| problem.message.as_str())
        .collect();
    // Цвет текста - как у подчёркивания: красный, если среди них есть ошибка.
    let error = found.iter().any(|problem| problem.is_error);

    (!found.is_empty()).then(|| (texts.join(" · "), error))
}

/// Подсказка отметки строки `line` у полосы: тексты её замечаний, ошибки первыми.
pub(super) fn mark_text(path: &PathBuf, line: usize, views: &ViewReader) -> Option<(String, bool)> {
    let (all, last) = shown_problems(path, views)?;
    let starts = starts(&all, last);
    let start = starts.iter().find(|start| start.line == line)?;

    Some((start.text.to_string(), start.is_error))
}

/// Начало первой ошибки (иначе - предупреждения) на строке `line` файла `path`.
pub(super) fn first_problem(
    path: &PathBuf,
    line: usize,
    views: &ViewReader,
) -> Option<TextPosition> {
    let (all, last) = shown_problems(path, views)?;

    (all.iter())
        .filter(|problem| problem.start.line.min(last) == line)
        .min_by_key(|problem| (!problem.is_error, problem.start.column))
        .map(|problem| problem.start)
}

/// Замечания серверов, накрывающие курсор `at` текста `snapshot`, - в единицах UTF-16, как их
/// прислал сервер: контекст вопроса об исправлениях у места.
pub(super) fn server_problems_at(
    path: &PathBuf,
    at: TextPosition,
    views: &ViewReader,
) -> Vec<Problem> {
    let Some((served, text)) = views.read::<Problems>(path).zip(views.read::<Text>(path)) else {
        return Vec::new();
    };
    let line = match at.line < text.snapshot.line_count() {
        true => text.snapshot.line(at.line),
        false => String::new(),
    };
    let column = line.chars().take(at.column).map(char::len_utf16).sum();
    let at = TextPosition { column, ..at };

    (served.iter())
        .filter(|(start, end, _)| *start <= at && at <= *end)
        .map(|(start, end, problem)| Problem {
            start,
            end,
            ..problem.clone()
        })
        .collect()
}
