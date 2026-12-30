//! Поиск файла по имени: читает список файлов проекта, отбирает подходящие под набранное и
//! показывает лучшие.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::TextPosition;
use pepe_lib::{
    infra::failure::Failure,
    search::{
        files::{MAX_FILES, MAX_RESULTS, by_path_suffix, split_position},
        fuzzy,
        scope::SearchScope,
    },
};
use pepe_ui::{
    draw::parts::FoundFileRow,
    text::{Phrase, UiText},
};

use super::{
    Search,
    line::{SearchLine, SearchMode},
    msg::SearchMsg,
    view::SearchKind,
};
use crate::{
    exec::{
        Cx,
        view::{OpenCause, Project, WorkRank},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    texts::msg::{JumpCause, OpenParams, TextsMsg},
    widget::list::List,
};

pub(super) const SCAN_PROJECT: RequestSlot = RequestSlot::new("walk");
pub(super) const RANK_FILES: RequestSlot = RequestSlot::new("rank");

/// Файлы проекта и подходящие из них.
#[derive(Default)]
pub(super) struct FileSearch {
    pub(super) names: Arc<ListedNames>,
    pub(super) rows: Vec<FileMatch>,
    pub(super) list: List,
    pub(super) version: u64,
    /// Набранное, по которому составлен список: пока оно то же, выбор остаётся на месте.
    ranked_query: Option<String>,
}

impl FileSearch {
    /// Те же файлы проекта, но без списка найденного.
    pub(super) fn without_results(&self) -> FileSearch {
        FileSearch {
            names: self.names.clone(),
            ..FileSearch::default()
        }
    }
}

/// Пути файлов от корня проекта, какими их показывают и сравнивают с набранным.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListedNames {
    names: Vec<String>,
    /// Настоящие пути тех, чьё имя не в UTF-8: показанное имя ведёт в никуда.
    unprintable: BTreeMap<String, PathBuf>,
}

impl ListedNames {
    fn new(paths: Vec<PathBuf>) -> Self {
        let mut unprintable = BTreeMap::new();
        let names = paths
            .into_iter()
            .map(|path| match path.into_os_string().into_string() {
                Ok(name) => name,
                Err(path) => {
                    let name = path.to_string_lossy().into_owned();
                    unprintable.insert(name.clone(), path.into());

                    name
                }
            });

        ListedNames {
            names: names.collect(),
            unprintable,
        }
    }

    pub(super) fn count(&self) -> usize {
        self.names.len()
    }

    /// Путь файла, показанного как `name`.
    fn path<'a>(&'a self, name: &'a str) -> &'a Path {
        self.unprintable
            .get(name)
            .map_or(Path::new(name), |path| path)
    }
}

pub(super) struct FileMatch {
    path: PathBuf,
    /// Путь от корня проекта.
    label: String,
    /// Номера символов пути, совпавших с набранным.
    letters: Vec<usize>,
    /// Строка и столбец, к которым перейти: их набирают после имени.
    position: Option<TextPosition>,
}

impl FileMatch {
    fn new(
        (label, path): (String, PathBuf),
        typed_text: &str,
        position: Option<TextPosition>,
    ) -> Self {
        let mut file_match = FileMatch {
            path,
            label,
            letters: Vec::new(),
            position,
        };
        let fuzzy_match = fuzzy::FuzzyQuery::new(typed_text).find(file_match.parts().1);
        file_match.letters = fuzzy_match.map_or(Vec::new(), |fuzzy_match| fuzzy_match.letters());

        file_match
    }

    fn parts(&self) -> (&str, &str) {
        self.label.rsplit_once('/').unwrap_or(("", &self.label))
    }

    /// Строка списка; у файла в корне вместо каталога показано имя проекта `root`.
    pub(super) fn row<'a>(&'a self, root: &'a str) -> FoundFileRow<'a> {
        let (dir, name) = self.parts();

        FoundFileRow {
            path: &self.path,
            name,
            dir: if dir.is_empty() { root } else { dir },
            letters: &self.letters,
            position: self.position,
        }
    }
}

impl Search {
    /// Открывает окошко поиска файла с выделенным именем или путём, а открытое закрывает. Пока файлы
    /// проекта читаются заново, список составлен по прежним.
    pub(super) fn open_files(&mut self, cause: OpenCause, cx: &mut Cx<Self>) {
        if self.files().is_some() {
            self.close(cx);
            return;
        }
        if cx.views().project().is_none() {
            return cx.refuse(UiText::NoProject);
        }
        let query = self.query_from_selection(SearchKind::File, cx);
        self.close(cx);
        let mut files = std::mem::take(&mut self.saved_search.files);
        files.ranked_query = None;
        self.open(
            cause,
            (query.unwrap_or_default(), None),
            SearchMode::File(files),
            cx,
        );
        self.scan_project(cx);
        self.rank_files(cx);
    }

    fn files(&self) -> Option<(&SearchLine, &FileSearch)> {
        let line = self.line.get(&())?;
        match &line.mode {
            SearchMode::File(files) => Some((line, files)),
            _ => None,
        }
    }

    fn files_mut(&mut self, cx: &mut Cx<Self>) -> Option<&mut FileSearch> {
        self.files()?;
        match &mut self.line.get_mut(&(), cx)?.mode {
            SearchMode::File(files) => Some(files),
            _ => None,
        }
    }

    /// Читает список файлов проекта.
    fn scan_project(&mut self, cx: &mut Cx<Self>) {
        let Some(root) = cx.read::<Project>(&()).cloned() else {
            return;
        };
        let project_root = root.clone();
        let query = Query::cancellable(WorkQueue::Search, move |system, token| {
            let files =
                system.list_project_files(&root, &SearchScope::default(), &|| token.is_needed())?;

            Ok((ListedNames::new(files.paths), files.is_truncated))
        });
        cx.query(
            query
                .in_slot(SCAN_PROJECT)
                .shown(UiText::WorkSearching, WorkRank::Requested),
            move |answer| SearchMsg::FilesListed {
                root: project_root.clone(),
                answer,
            },
        );
    }

    /// Файлы появились, пропали или переехали: если окошко открыто, читает их список заново.
    pub(super) fn files_moved(&mut self, cx: &mut Cx<Self>) {
        if self.files().is_some() {
            self.scan_project(cx);
        }
    }

    /// Список файлов проекта `root` прочитан; если он другой, найденное составляется заново.
    pub(super) fn scan_finished(
        &mut self,
        root: PathBuf,
        answer: Answer<Result<(ListedNames, bool), Failure>>,
        cx: &mut Cx<Self>,
    ) {
        if cx.read::<Project>(&()) != Some(&root) {
            return;
        }
        let (names, is_truncated) = match answer {
            Answer::Fresh(Ok(listed)) | Answer::Cached(Ok(listed)) => listed,
            // Прежний список полезнее пустого.
            Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                return cx.tell_failure(UiText::FindFile, error);
            }
            Answer::Failed => return cx.tell_failure(UiText::FindFile, UiText::InternalError),
        };
        if is_truncated {
            cx.tell(UiText::FindFile, Phrase::WalkLimit(MAX_FILES));
        }
        let Some((_, files)) = self.files() else {
            self.saved_search.files.names = Arc::new(names);
            return;
        };
        if *files.names != names
            && let Some(files) = self.files_mut(cx)
        {
            files.names = Arc::new(names);
            files.version += 1;
            self.rank_files(cx);
        }
    }

    /// Отбирает файлы, подходящие под набранное, лучшие первыми.
    pub(super) fn rank_files(&mut self, cx: &mut Cx<Self>) {
        let Some(((line, files), root)) = self.files().zip(cx.read::<Project>(&())) else {
            return;
        };
        let (names, text) = (files.names.clone(), line.query_field.text());
        let is_absolute = text.trim_start().starts_with('/');
        let typed_text = split_position(text, root).0.to_owned();
        let query = Query::cancellable(WorkQueue::Search, move |_, token| {
            if !token.is_needed() {
                return Vec::new();
            }
            let mut matches = match is_absolute {
                true => by_path_suffix(&names.names, &typed_text),
                false => Vec::new(),
            };
            let is_stale = || !token.is_needed();
            for file in fuzzy::rank(&names.names, &typed_text, true, MAX_RESULTS, &is_stale) {
                if matches.len() < MAX_RESULTS && !matches.contains(&file) {
                    matches.push(file);
                }
            }

            matches.into_iter().cloned().collect()
        });
        cx.query(query.in_slot(RANK_FILES), SearchMsg::Ranked);
    }

    /// Пришли подходящие файлы: составляет список. Выбор остаётся на прежней строке, если набранное
    /// то же, иначе переходит на первую.
    pub(super) fn ranking_received(&mut self, answer: Answer<Vec<String>>, cx: &mut Cx<Self>) {
        let Some(((line, _), root)) = self.files().zip(cx.read::<Project>(&())) else {
            return;
        };
        let names = match answer {
            Answer::Fresh(names) | Answer::Cached(names) => names,
            Answer::Failed => Vec::new(),
        };
        let text = line.query_field.text().to_owned();
        let Some(files) = self.files_mut(cx) else {
            return;
        };
        let (typed_text, position) = split_position(&text, root);
        let names = names.into_iter();
        let rows: Vec<_> = names
            .map(|label| {
                let path = root.join(files.names.path(&label));

                FileMatch::new((label, path), typed_text, position)
            })
            .collect();
        let kept_row = (files.ranked_query.as_ref() == Some(&text))
            .then(|| files.rows.get(files.list.selected()))
            .flatten()
            .and_then(|selected| rows.iter().position(|row| row.label == selected.label));
        files.list = List::new(kept_row.unwrap_or(0));
        (files.rows, files.ranked_query) = (rows, Some(text));
        files.version += 1;
    }

    /// Открывает выбранный файл во вкладке и закрывает окошко; если список пуст, ничего не делает.
    pub(super) fn open_file(&mut self, is_aside: bool, cx: &mut Cx<Self>) {
        let selected = self
            .files()
            .and_then(|(_, files)| files.rows.get(files.list.selected()));
        let Some((path, position)) =
            selected.map(|selected| (selected.path.clone(), selected.position))
        else {
            return;
        };
        self.close(cx);
        let params = OpenParams {
            in_other_pane: is_aside,
            show: true,
            cause: JumpCause::SearchResult,
            ..OpenParams::default()
        };
        let target = position.map(|position| (position.line, position.column).into());
        cx.send(TextsMsg::Open {
            path,
            at: target,
            params,
        });
    }
}
