//! Копии открытых текстов вслед за правками - общее для держателей копий, сдвигающих своё за
//! правками; сдвиг места - `pepe_lib::lang::syntax::follow`.

use std::{collections::HashMap, path::PathBuf};

pub(crate) use pepe_lib::lang::syntax::follow::{
    moved, moved_line, shift_colors, shift_contracts, shift_folds, shift_token,
};

use crate::editor::texts::msg::{Doc, Held, TextsState};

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
