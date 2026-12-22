//! Файлы проекта, поиск и замена в них.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{Query, SearchFlags};
use pepe_lib::{
    infra::util::relative,
    search::project_search::{
        FoundLine,
        replace::{ReplaceError, prepare_replacement, replaced_text},
        scan,
    },
};
use pepe_ui::text::{Phrase, UiText, t};

/// Поиск по проекту.
pub struct ProjectQuery {
    pub root: PathBuf,
    pub query: Arc<Query>,
    /// Искомое, каким его набрали.
    pub text: String,
    /// Кодировки открытых файлов не в UTF-8.
    pub encodings: scan::Encodings,
}

/// Найденное по проекту.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectMatches {
    /// Искомое и переключатели.
    pub query: (String, SearchFlags),
    pub lines: Arc<[FoundLine]>,
    /// Найдено больше, чем в `lines`.
    pub is_truncated: bool,
    /// Не нашлось ничего, а в проекте есть близкое имя.
    pub suggestion: Option<String>,
}

pub fn search_project(grep: &ProjectQuery, still: &(dyn Fn() -> bool + Sync)) -> ProjectMatches {
    let ProjectQuery {
        root,
        query,
        text,
        encodings,
    } = grep;
    let stale = || !still();
    let (lines, more) = scan::search(root, query, encodings, &stale);
    let guesses = lines.is_empty() && still() && !query.flags().regex;

    ProjectMatches {
        query: (text.clone(), query.flags()),
        lines: lines.into(),
        is_truncated: more,
        suggestion: guesses
            .then(|| scan::suggest_name(root, text, &stale))
            .flatten(),
    }
}

/// Что чем заменять.
#[derive(Debug)]
pub struct Replacement {
    pub root: PathBuf,
    pub query: Arc<Query>,
    pub new_text: String,
}

impl Replacement {
    pub fn query_and_replacement(&self) -> (&Query, &str) {
        (&self.query, &self.new_text)
    }

    /// Файл `path` и почему он не заменён.
    pub fn failure_message(&self, path: &Path, why: &str) -> String {
        format!("{}: {why}", relative(path, &self.root).display())
    }
}

/// Есть ли в файле что менять; символ не его кодировки - есть: о нём скажет запись.
pub fn has_matches(path: &Path, swap: &Replacement) -> bool {
    !matches!(replaced_text(path, swap.query_and_replacement()), Ok(None))
}

/// Меняет файл; итог - сколько замен или отказ словами. `meanwhile` - между чтением и записью.
pub fn replace_in_file(
    path: &Path,
    swap: &Replacement,
    meanwhile: impl FnOnce(),
) -> Result<usize, String> {
    let done = prepare_replacement(path, swap.query_and_replacement()).and_then(|ready| {
        meanwhile();

        ready.map_or(Ok(0), |ready| ready.write())
    });

    done.map_err(|refusal| match refusal {
        ReplaceError::Changed => swap.failure_message(path, t(UiText::ChangedMeanwhile)),
        ReplaceError::Unencodable(sign) => {
            let name = relative(path, &swap.root).display();

            Phrase::Unencodable(&name, sign).to_string()
        }
        ReplaceError::Failed(error) => swap.failure_message(path, &error.to_string()),
    })
}
