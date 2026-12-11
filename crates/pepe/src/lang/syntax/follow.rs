//! Места в тексте вслед за правками: строка и место (строка, столбец) после правок
//! `pepe_core::Change`, копии открытых текстов - общее для держателей копий, сдвигающих своё
//! за правками.

use std::{collections::HashMap, path::PathBuf};

use crate::editor::texts::msg::{Doc, Held, TextsState};

/// Строка `line` после правок `moves`: до начала правки - на месте, после её конца - вслед за
/// ним; `None` - начало строки заменено.
pub(crate) fn moved_line(line: usize, moves: &[pepe_core::Change]) -> Option<usize> {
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
pub(crate) fn moved(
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

/// Правки копии `held` от текста с номером `at` (`None` - текста ещё не было) до нынешнего;
/// копия их не помнит - правок нет. `at` становится номером нынешнего текста.
pub(crate) fn since(at: &mut Option<u64>, held: &Held) -> Vec<pepe_core::Change> {
    match at.replace(held.doc.revision) {
        Some(at) => held.since(at).map(<[_]>::to_vec).unwrap_or_default(),
        None => Vec::new(),
    }
}

/// Копия текста `doc` у держателя копий `docs` после правок `changes`: копии не было - берётся
/// с нуля.
pub(crate) fn keep<'a>(
    docs: &'a mut HashMap<PathBuf, Held>,
    doc: &Doc,
    changes: &[pepe_core::Change],
) -> &'a Held {
    let held = docs
        .entry(doc.path.clone())
        .and_modify(|held| held.edited(doc, changes))
        .or_insert_with(|| Held::new(doc.clone()));

    &*held
}

/// Повтор `state` после сброса у держателя копий `docs`: пути пропавших текстов (забыть) и
/// тексты, которые взять заново (`true` - новый, `false` - другой номер, разрыв); у текстов с тем
/// же номером - отметка правок из повтора.
pub(crate) fn resync<'a>(
    docs: &mut HashMap<PathBuf, Held>,
    state: &'a TextsState,
) -> (Vec<PathBuf>, Vec<(&'a Doc, bool)>) {
    // Тот же номер: правки могли отметиться записью (`Saved`), факт о ней не дошёл.
    for doc in state.docs.iter() {
        if let Some(held) = docs
            .get_mut(&doc.path)
            .filter(|held| held.doc.revision == doc.revision)
        {
            held.mark(doc.dirty);
        }
    }
    let gone = (docs.keys())
        .filter(|path| !state.has(path))
        .cloned()
        .collect();
    let fresh = (state.docs.iter())
        .filter_map(|doc| match docs.get(&doc.path) {
            None => Some((doc, true)),
            Some(held) => (held.doc.revision != doc.revision).then_some((doc, false)),
        })
        .collect();

    (gone, fresh)
}

/// `Saved` у держателя копий `docs`: записанный текст `path` - без правок (`clean`) или с ними;
/// номер текста тот же.
pub(crate) fn saved(docs: &mut HashMap<PathBuf, Held>, path: &std::path::Path, clean: bool) {
    if let Some(held) = docs.get_mut(path) {
        held.mark(!clean);
    }
}
