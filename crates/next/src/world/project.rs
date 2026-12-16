//! Файлы проекта, поиск и замена в них.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{Flags, Query};
use pepe_lib::{
    infra::util::relative,
    search::project_search::{
        Line, scan,
        swap::{Refusal, ready, swapped},
    },
};
use pepe_ui::text::{Phrase, Text, t};

/// Поиск по проекту.
pub struct Grep {
    pub root: PathBuf,
    pub query: Arc<Query>,
    /// Искомое, каким его набрали.
    pub text: String,
    /// Кодировки открытых файлов не в UTF-8.
    pub encodings: scan::Encodings,
}

/// Найденное по проекту.
#[derive(Clone, Debug, PartialEq)]
pub struct Grepped {
    /// Искомое и переключатели.
    pub of: (String, Flags),
    pub lines: Arc<[Line]>,
    /// Найдено больше, чем в `lines`.
    pub more: bool,
    /// Не нашлось ничего, а в проекте есть близкое имя.
    pub guess: Option<String>,
}

pub fn grep(grep: &Grep, still: &(dyn Fn() -> bool + Sync)) -> Grepped {
    let Grep {
        root,
        query,
        text,
        encodings,
    } = grep;
    let stale = || !still();
    let (lines, more) = scan::search(root, query, encodings, &stale);
    let guesses = lines.is_empty() && still() && !query.flags().regex;

    Grepped {
        of: (text.clone(), query.flags()),
        lines: lines.into(),
        more,
        guess: guesses.then(|| scan::guess(root, text, &stale)).flatten(),
    }
}

/// Что чем заменять.
#[derive(Debug)]
pub struct Swap {
    pub root: PathBuf,
    pub query: Arc<Query>,
    pub with: String,
}

impl Swap {
    pub fn by(&self) -> (&Query, &str) {
        (&self.query, &self.with)
    }

    /// Файл `path` и почему он не заменён.
    pub fn refused(&self, path: &Path, why: &str) -> String {
        format!("{}: {why}", relative(path, &self.root).display())
    }
}

/// Есть ли в файле что менять; знак не его кодировки - есть: о нём скажет запись.
pub fn fits(path: &Path, swap: &Swap) -> bool {
    !matches!(swapped(path, swap.by()), Ok(None))
}

/// Меняет файл; итог - сколько замен или отказ словами. `meanwhile` - между чтением и записью.
pub fn swap(path: &Path, swap: &Swap, meanwhile: impl FnOnce()) -> Result<usize, String> {
    let done = ready(path, swap.by()).and_then(|ready| {
        meanwhile();

        ready.map_or(Ok(0), |ready| ready.write())
    });

    done.map_err(|refusal| match refusal {
        Refusal::Changed => swap.refused(path, t(Text::ChangedMeanwhile)),
        Refusal::Unencodable(sign) => {
            let name = relative(path, &swap.root).display();

            Phrase::Unencodable(&name, sign).to_string()
        }
        Refusal::Failed(error) => swap.refused(path, &error.to_string()),
    })
}
