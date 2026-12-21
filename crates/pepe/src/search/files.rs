//! Поиск файла по имени: файлы проекта, ранжирование набранного, список.

use std::{path::PathBuf, sync::Arc};

use pepe_core::Cursor;
use pepe_lib::search::{
    files::{FILES, WALKED, by_tail, split_place},
    fuzzy,
};
use pepe_ui::{draw::pen::FileRow, text::Phrase};

use super::{
    Search,
    line::{Line, Of},
    msg::SearchMsg,
    paint,
};
use crate::{
    exec::{
        Cx,
        view::{Origin, Project, WorkIndicator},
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    status::msg::StatusMsg,
    texts::msg::{Cause, How, TextsMsg},
    widget::list::{List, Rows},
};

/// Места обхода проекта и ранжирования.
pub(super) const WALK: RequestSlot = RequestSlot::new("walk");
pub(super) const RANK: RequestSlot = RequestSlot::new("rank");

/// Файлы проекта и подходящие из них.
#[derive(Default)]
pub(super) struct Files {
    /// Пути от корня проекта.
    pub(super) names: Arc<Vec<String>>,
    pub(super) rows: Vec<Hit>,
    pub(super) list: List,
    pub(super) version: u64,
    /// Набранное, по которому составлен список: у того же набранного выбор стоит.
    ranked: Option<String>,
}

impl Files {
    /// Файлы проекта без списка.
    pub(super) fn spared(&self) -> Files {
        Files {
            names: self.names.clone(),
            ..Files::default()
        }
    }
}

pub(super) struct Hit {
    path: PathBuf,
    /// Путь от корня проекта.
    label: String,
    /// Номера символов набранного в имени.
    letters: Vec<usize>,
    /// Место, к которому перейти.
    place: Option<Cursor>,
}

impl Hit {
    fn new(label: String, root: &std::path::Path, typed: &str, place: Option<Cursor>) -> Self {
        let mut hit = Hit {
            path: root.join(&label),
            label,
            letters: Vec::new(),
            place,
        };
        let found = fuzzy::Query::new(typed).find(hit.parts().1);
        hit.letters = found.map_or(Vec::new(), |found| found.letters());

        hit
    }

    /// Каталог и имя.
    fn parts(&self) -> (&str, &str) {
        self.label.rsplit_once('/').unwrap_or(("", &self.label))
    }

    /// Строка списка; у файла в корне каталогом - имя проекта `root`.
    pub(super) fn row<'a>(&'a self, root: &'a str) -> FileRow<'a> {
        let (dir, name) = self.parts();

        FileRow {
            path: &self.path,
            name,
            dir: if dir.is_empty() { root } else { dir },
            letters: &self.letters,
            place: self.place,
        }
    }
}

impl Search {
    /// Окошко поиска файла: файлы проекта - заново, список - по прежним; открытое закрывается.
    pub(super) fn open_files(&mut self, origin: Origin, cx: &mut Cx<Self>) {
        if self.files().is_some() {
            self.close(cx);
            return;
        }
        if cx.read::<Project>(&()).is_none() {
            return;
        }
        self.close(cx);
        let mut files = std::mem::take(&mut self.kept.files);
        files.ranked = None;
        self.open(origin, (String::new(), None), Of::File(files), cx);
        self.walk(cx);
        self.rank(cx);
    }

    fn files(&self) -> Option<(&Line, &Files)> {
        let line = self.line.get(&())?;
        match &line.of {
            Of::File(files) => Some((line, files)),
            _ => None,
        }
    }

    fn files_mut(&mut self, cx: &mut Cx<Self>) -> Option<&mut Files> {
        self.files()?;
        match &mut self.line.get_mut(&(), cx)?.of {
            Of::File(files) => Some(files),
            _ => None,
        }
    }

    /// Обходит проект.
    fn walk(&mut self, cx: &mut Cx<Self>) {
        let Some(root) = cx.read::<Project>(&()).cloned() else {
            return;
        };
        let of = root.clone();
        let walk = Query::cancellable(WorkQueue::Search, move |world, wanted| {
            let (files, cut) = world.list_project_files(&root, &|| wanted.is_needed());
            let names = files.into_iter();

            (
                names.map(|it| it.to_string_lossy().into_owned()).collect(),
                cut,
            )
        });
        cx.query(
            walk.in_slot(WALK).indicator(WorkIndicator::Searching),
            move |answer| SearchMsg::Walked {
                root: of.clone(),
                answer,
            },
        );
    }

    /// Файлы появились, пропали или переехали, а их список открыт.
    pub(super) fn files_moved(&mut self, cx: &mut Cx<Self>) {
        if self.files().is_some() {
            self.walk(cx);
        }
    }

    /// Файлы проекта `root` прочитаны: сменились - список заново.
    pub(super) fn walked(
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
            cx.send(StatusMsg::Show(Phrase::WalkLimit(WALKED).to_string()));
        }
        let Some((_, files)) = self.files() else {
            self.kept.files.names = Arc::new(names);
            return;
        };
        if *files.names != names
            && let Some(files) = self.files_mut(cx)
        {
            files.names = Arc::new(names);
            files.version += 1;
            self.rank(cx);
        }
    }

    /// Файлы, подходящие под набранное, лучшие первыми.
    pub(super) fn rank(&mut self, cx: &mut Cx<Self>) {
        let Some(((line, files), root)) = self.files().zip(cx.read::<Project>(&())) else {
            return;
        };
        let (names, text) = (files.names.clone(), line.query.text());
        let absolute = text.trim_start().starts_with('/');
        let typed = split_place(text, root).0.to_owned();
        let rank = Query::cancellable(WorkQueue::Search, move |_, wanted| {
            if !wanted.is_needed() {
                return Vec::new();
            }
            let mut found = match absolute {
                true => by_tail(&names, &typed),
                false => Vec::new(),
            };
            for file in fuzzy::rank(&names, &typed, true, FILES) {
                if found.len() < FILES && !found.contains(&file) {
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
        let text = line.query.text().to_owned();
        let Some(files) = self.files_mut(cx) else {
            return;
        };
        let (typed, place) = split_place(&text, root);
        let names = names.into_iter();
        let rows: Vec<_> = names.map(|it| Hit::new(it, root, typed, place)).collect();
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
        let how = How {
            aside,
            show: true,
            cause: Cause::Chosen,
            ..How::default()
        };
        let at = at.map(|at| (at.line, at.column).into());
        cx.send(TextsMsg::Open { path, at, how });
    }

    /// Строки списка файлов и сколько их видно.
    pub(super) fn file_rows(&self, cx: &Cx<Self>) -> Rows<'static> {
        Rows::Even {
            count: self.files().map_or(0, |(_, files)| files.rows.len()),
            page: paint::files_page(cx.look(), &cx.views()),
        }
    }
}
