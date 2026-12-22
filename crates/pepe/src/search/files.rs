//! Поиск файла по имени: файлы проекта, ранжирование набранного, список.

use std::{path::PathBuf, sync::Arc};

use pepe_core::TextPosition;
use pepe_lib::search::{
    files::{MAX_FILES, MAX_RESULTS, by_path_suffix, split_position},
    fuzzy,
};
use pepe_ui::{draw::parts::FoundFileRow, text::Phrase};

use super::{
    Search,
    line::{SearchLine, SearchMode},
    msg::SearchMsg,
    paint,
};
use crate::{
    exec::{
        Cx,
        view::{OpenCause, Project, WorkIndicator},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    status::msg::StatusMsg,
    texts::msg::{JumpCause, OpenParams, TextsMsg},
    widget::list::{List, Rows},
};

/// Места обхода проекта и ранжирования.
pub(super) const SCAN_PROJECT: RequestSlot = RequestSlot::new("walk");
pub(super) const RANK: RequestSlot = RequestSlot::new("rank");

/// Файлы проекта и подходящие из них.
#[derive(Default)]
pub(super) struct FileSearch {
    /// Пути от корня проекта.
    pub(super) names: Arc<Vec<String>>,
    pub(super) rows: Vec<FileMatch>,
    pub(super) list: List,
    pub(super) version: u64,
    /// Набранное, по которому составлен список: у того же набранного выбор стоит.
    ranked: Option<String>,
}

impl FileSearch {
    /// Файлы проекта без списка.
    pub(super) fn without_results(&self) -> FileSearch {
        FileSearch {
            names: self.names.clone(),
            ..FileSearch::default()
        }
    }
}

pub(super) struct FileMatch {
    path: PathBuf,
    /// Путь от корня проекта.
    label: String,
    /// Номера символов набранного в имени.
    letters: Vec<usize>,
    /// Место, к которому перейти.
    place: Option<TextPosition>,
}

impl FileMatch {
    fn new(
        label: String,
        root: &std::path::Path,
        typed: &str,
        place: Option<TextPosition>,
    ) -> Self {
        let mut hit = FileMatch {
            path: root.join(&label),
            label,
            letters: Vec::new(),
            place,
        };
        let found = fuzzy::FuzzyQuery::new(typed).find(hit.parts().1);
        hit.letters = found.map_or(Vec::new(), |found| found.letters());

        hit
    }

    /// Каталог и имя.
    fn parts(&self) -> (&str, &str) {
        self.label.rsplit_once('/').unwrap_or(("", &self.label))
    }

    /// Строка списка; у файла в корне каталогом - имя проекта `root`.
    pub(super) fn row<'a>(&'a self, root: &'a str) -> FoundFileRow<'a> {
        let (dir, name) = self.parts();

        FoundFileRow {
            path: &self.path,
            name,
            dir: if dir.is_empty() { root } else { dir },
            letters: &self.letters,
            position: self.place,
        }
    }
}

impl Search {
    /// Окошко поиска файла: файлы проекта - заново, список - по прежним; открытое закрывается.
    pub(super) fn open_files(&mut self, cause: OpenCause, cx: &mut Cx<Self>) {
        if self.files().is_some() {
            self.close(cx);
            return;
        }
        if cx.read::<Project>(&()).is_none() {
            return;
        }
        self.close(cx);
        let mut files = std::mem::take(&mut self.saved.files);
        files.ranked = None;
        self.open(cause, (String::new(), None), SearchMode::File(files), cx);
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

    /// Обходит проект.
    fn scan_project(&mut self, cx: &mut Cx<Self>) {
        let Some(root) = cx.read::<Project>(&()).cloned() else {
            return;
        };
        let of = root.clone();
        let walk = Query::cancellable(WorkQueue::Search, move |system, wanted| {
            let (files, cut) = system.list_project_files(&root, &|| wanted.is_needed());
            let names = files.into_iter();

            (
                names.map(|it| it.to_string_lossy().into_owned()).collect(),
                cut,
            )
        });
        cx.query(
            walk.in_slot(SCAN_PROJECT)
                .indicator(WorkIndicator::Searching),
            move |answer| SearchMsg::FilesListed {
                root: of.clone(),
                answer,
            },
        );
    }

    /// Файлы появились, пропали или переехали, а их список открыт.
    pub(super) fn files_moved(&mut self, cx: &mut Cx<Self>) {
        if self.files().is_some() {
            self.scan_project(cx);
        }
    }

    /// Файлы проекта `root` прочитаны: сменились - список заново.
    pub(super) fn scan_finished(
        &mut self,
        root: PathBuf,
        answer: Answer<(Vec<String>, bool)>,
        cx: &mut Cx<Self>,
    ) {
        if cx.read::<Project>(&()) != Some(&root) {
            return;
        }
        let (names, cut) = match answer {
            Answer::Fresh(walked) | Answer::Cached(walked) => walked,
            Answer::Failed => Default::default(),
        };
        if cut {
            cx.send(StatusMsg::Show(Phrase::WalkLimit(MAX_FILES).to_string()));
        }
        let Some((_, files)) = self.files() else {
            self.saved.files.names = Arc::new(names);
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

    /// Файлы, подходящие под набранное, лучшие первыми.
    pub(super) fn rank_files(&mut self, cx: &mut Cx<Self>) {
        let Some(((line, files), root)) = self.files().zip(cx.read::<Project>(&())) else {
            return;
        };
        let (names, text) = (files.names.clone(), line.query_field.text());
        let absolute = text.trim_start().starts_with('/');
        let typed = split_position(text, root).0.to_owned();
        let rank = Query::cancellable(WorkQueue::Search, move |_, wanted| {
            if !wanted.is_needed() {
                return Vec::new();
            }
            let mut found = match absolute {
                true => by_path_suffix(&names, &typed),
                false => Vec::new(),
            };
            for file in fuzzy::rank(&names, &typed, true, MAX_RESULTS) {
                if found.len() < MAX_RESULTS && !found.contains(&file) {
                    found.push(file);
                }
            }

            found.into_iter().cloned().collect()
        });
        cx.query(rank.in_slot(RANK), SearchMsg::Ranked);
    }

    /// Список - с буквами набранного и местом из него; выбор - на прежней строке, если набранное
    /// то же, иначе на первой.
    pub(super) fn ranked(&mut self, answer: Answer<Vec<String>>, cx: &mut Cx<Self>) {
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
        let (typed, place) = split_position(&text, root);
        let names = names.into_iter();
        let rows: Vec<_> = names
            .map(|it| FileMatch::new(it, root, typed, place))
            .collect();
        let kept = (files.ranked.as_ref() == Some(&text))
            .then(|| files.rows.get(files.list.selected()))
            .flatten()
            .and_then(|old| rows.iter().position(|row| row.label == old.label));
        files.list = List::new(kept.unwrap_or(0));
        (files.rows, files.ranked) = (rows, Some(text));
        files.version += 1;
    }

    /// Выбранный файл - во вкладку, окошко закрыто; список пуст - ничего.
    pub(super) fn open_file(&mut self, aside: bool, cx: &mut Cx<Self>) {
        let hit = self
            .files()
            .and_then(|(_, files)| files.rows.get(files.list.selected()));
        let Some((path, at)) = hit.map(|hit| (hit.path.clone(), hit.place)) else {
            return;
        };
        self.close(cx);
        let how = OpenParams {
            in_other_pane: aside,
            show: true,
            cause: JumpCause::SearchResult,
            ..OpenParams::default()
        };
        let at = at.map(|at| (at.line, at.column).into());
        cx.send(TextsMsg::Open { path, at, how });
    }

    /// Строки списка файлов и сколько их видно.
    pub(super) fn file_rows(&self, cx: &Cx<Self>) -> Rows<'static> {
        Rows::Even {
            count: self.files().map_or(0, |(_, files)| files.rows.len()),
            page: paint::files_page(cx.style(), &cx.views()),
        }
    }
}
