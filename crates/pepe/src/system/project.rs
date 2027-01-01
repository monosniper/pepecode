//! Файлы проекта, поиск и замена в них.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{Query, SearchFlags, visible_path};
use pepe_lib::{
    infra::{failure::Failure, util::relative},
    search::{
        project_search::{
            FoundLine,
            replace::{self, ReplaceError, prepare_replacement},
            scan::{self, FoundLines, OpenTexts},
        },
        scope::SearchScope,
    },
};
use pepe_ui::text::{Phrase, UiText, shown};

/// Что искать по проекту.
pub struct ProjectQuery {
    pub root: PathBuf,
    pub query: Arc<Query>,
    /// Искомое в том виде, в каком его набрали.
    pub text: String,
    pub scope: SearchScope,
    pub open_texts: OpenTexts,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectMatches {
    /// Искомое и переключатели.
    pub query: (String, SearchFlags),
    pub scope: SearchScope,
    pub lines: Arc<[FoundLine]>,
    /// Нашлось больше, чем в `lines`.
    pub is_truncated: bool,
    /// Просмотрены не все файлы: список обрезан, часть файлов не прочиталась или поиск в них
    /// оборвала внутренняя ошибка.
    pub is_incomplete: bool,
    /// Похожее имя из проекта, если ничего не нашлось.
    pub suggestion: Option<String>,
}

pub fn search_project(
    project_query: &ProjectQuery,
    is_needed: &(dyn Fn() -> bool + Sync),
) -> ProjectMatches {
    let ProjectQuery {
        root,
        query,
        text,
        scope,
        open_texts,
    } = project_query;
    let is_cancelled = || !is_needed();
    let FoundLines {
        lines,
        is_truncated,
        is_incomplete,
    } = scan::search((root, scope), query, open_texts, &is_cancelled);
    let needs_suggestion = lines.is_empty() && is_needed() && !query.flags().regex;

    ProjectMatches {
        query: (text.clone(), query.flags()),
        scope: scope.clone(),
        lines: lines.into(),
        is_truncated,
        is_incomplete,
        suggestion: needs_suggestion
            .then(|| scan::suggest_name((root, scope), text, &is_cancelled))
            .flatten(),
    }
}

#[derive(Debug)]
pub struct Replacement {
    pub root: PathBuf,
    /// Где заменять.
    pub scope: SearchScope,
    pub query: Arc<Query>,
    pub new_text: String,
}

impl Replacement {
    pub fn query_and_replacement(&self) -> (&Query, &str) {
        (&self.query, &self.new_text)
    }

    /// Неудача `reason` с именем файла `path`.
    pub fn failure(&self, path: &Path, reason: Failure) -> Failure {
        let name = shown(visible_path(relative(path, &self.root)));

        reason.of(Phrase::OfFile(name))
    }
}

/// Есть ли в файле что менять. Если замену нельзя записать в кодировке файла, ответ тоже "да": об
/// этом сообщит сама запись. Файл, который велик или не читается, поиск пропускает, поэтому и
/// менять в нём нечего.
pub fn has_matches(path: &Path, replacement: &Replacement) -> bool {
    replace::has_matches(path, &replacement.query)
}

/// Заменяет найденное в файле и возвращает число замен или текст отказа. `before_write` вызывается
/// между чтением и записью; `backups` - каталог резервных копий.
pub fn replace_in_file(
    path: &Path,
    replacement: &Replacement,
    backups: Option<&Path>,
    before_write: impl FnOnce(),
) -> Result<usize, Failure> {
    let result =
        prepare_replacement(path, replacement.query_and_replacement()).and_then(|prepared| {
            before_write();

            prepared.map_or(Ok(0), |prepared| prepared.write(backups))
        });

    result.map_err(|error| match error {
        ReplaceError::Changed => replacement.failure(path, UiText::ChangedMeanwhile.into()),
        ReplaceError::Unencodable(unencodable) => {
            let name = visible_path(relative(path, &replacement.root));

            Phrase::Unencodable(shown(name), unencodable).into()
        }
        ReplaceError::UncertainEncoding => {
            replacement.failure(path, UiText::UncertainEncoding.into())
        }
        ReplaceError::Failed(error) => replacement.failure(path, error.into()),
    })
}
