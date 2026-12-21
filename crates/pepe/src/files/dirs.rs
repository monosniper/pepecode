//! Чтение каталогов дерева и раскрытие папки под протяжкой.

use super::msg::FilesMsg;
use super::shelf::Shelf;
use super::{Files, LEAD, opened};
use crate::{
    exec::{
        Cx,
        view::WorkIndicator,
        work::{Answer, Query, RequestSlot as At, WorkQueue},
    },
    status::msg::StatusMsg,
};
use pepe_core::Entry;
use pepe_lib::infra::guard::NOTICE;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Чтение каталогов.
impl Files {
    /// Читает каталог `dir`; прежнее его чтение больше не ждут. `loud` - просьба пользователя:
    /// знак работы и отказ словами, иначе нечитаемый каталог пуст.
    pub(super) fn list(&mut self, dir: PathBuf, loud: bool, cx: &mut Cx<Self>) {
        let of = dir.clone();
        let query = Query::new(WorkQueue::Reads, move |world| {
            let read = world.list_dir(&of);

            read.map_err(|error| format!("{}: {error}", of.display()))
        });
        let query = query.in_slot(At::for_file("dir", &dir));
        let query = if loud {
            query.indicator(WorkIndicator::Listing)
        } else {
            query
        };
        cx.query(query, move |answer| FilesMsg::Listed {
            dir: dir.clone(),
            loud,
            answer,
        });
    }

    /// Корень и раскрытые каталоги - заново.
    pub(super) fn list_all(&mut self, cx: &mut Cx<Self>) {
        let Some(shelf) = self.shelf.get(&()).filter(|it| opened(it)) else {
            return;
        };
        let open = shelf.tree.nodes().iter().filter(|node| node.open);
        let root = shelf.tree.root().to_owned();
        let dirs: Vec<PathBuf> = [root]
            .into_iter()
            .chain(open.map(|node| node.path.clone()))
            .collect();
        for dir in dirs {
            self.list(dir, false, cx);
        }
    }

    /// Заново - показанные каталоги, ближайшие к путям `paths`; с `direct` - только те, в которых
    /// пути лежат.
    pub(super) fn reread(&mut self, paths: &[PathBuf], direct: bool, cx: &mut Cx<Self>) {
        let Some(shelf) = self.shelf.get(&()).filter(|it| opened(it)) else {
            return;
        };
        let root = shelf.tree.root();
        let open = shelf.tree.nodes().iter().filter(|node| node.open);
        let shown: HashSet<&Path> = open.map(|node| node.path.as_path()).chain([root]).collect();
        let above = if direct { 1 } else { usize::MAX };
        let mut dirs: Vec<PathBuf> = Vec::new();
        for path in paths {
            let mut near = path.ancestors().skip(1).take(above);
            if let Some(dir) = near.find(|dir| shown.contains(dir))
                && !dirs.iter().any(|it| it == dir)
            {
                dirs.push(dir.to_owned());
            }
        }
        for dir in dirs {
            self.list(dir, false, cx);
        }
    }

    pub(super) fn listed(
        &mut self,
        dir: PathBuf,
        loud: bool,
        answer: Answer<Result<Vec<Entry>, String>>,
        cx: &mut Cx<Self>,
    ) {
        let read = match answer {
            Answer::Fresh(read) | Answer::Cached(read) => read,
            Answer::Failed => Err(NOTICE.into()),
        };
        let entries = match read {
            Ok(entries) => entries,
            Err(error) if loud => return cx.send(StatusMsg::Fail(error)),
            Err(_) => Vec::new(),
        };
        let page = self.page(&cx.views());
        let Some(shelf) = self.shelf.get_mut(&(), cx) else {
            return;
        };
        // Каталог, свёрнутый, пока читался, не трогается.
        let Some(unread) = shelf.tree.list(&dir, entries) else {
            return;
        };
        let rows = shelf.rows(page);
        shelf.sight.scroll_by(0.0, rows, cx.now);
        for dir in unread {
            self.list(dir, false, cx);
        }
        self.unfold(cx);
        self.settle(cx);
    }

    /// Каталоги, ждущие раскрытия, которые уже есть в дереве, раскрываются и читаются.
    pub(super) fn unfold(&mut self, cx: &mut Cx<Self>) {
        let Some(shelf) = self.shelf.get(&()) else {
            return;
        };
        let unfold = &mut self.unfold;
        let nodes = shelf.tree.nodes().iter().enumerate();
        let waited = nodes.filter(|(_, it)| it.dir && !it.open && unfold.remove(&it.path));
        // Раскрытие строк не добавляет: номера остаются.
        for row in waited.map(|(row, _)| row).collect::<Vec<_>>() {
            let dir = (self.shelf.get_mut(&(), cx))
                .and_then(|shelf| shelf.tree.toggle(row).map(Path::to_owned));
            if let Some(dir) = dir {
                self.list(dir, false, cx);
            }
        }
    }

    /// Ждавшие своих строк выбраны, к показываемой дерево прокручено.
    pub(super) fn settle(&mut self, cx: &mut Cx<Self>) {
        let Some(shelf) = self.shelf.get(&()) else {
            return;
        };
        let there = |path: &PathBuf| shelf.row_of(path).is_some();
        if self.awaited.last().is_some_and(there) {
            let chosen = std::mem::take(&mut self.awaited);
            if let Some(shelf) = self.shelf.get_mut(&(), cx) {
                shelf.tree.choose_all(chosen);
            }
        }
        let page = self.page(&cx.views());
        let sought = |shelf: &Shelf| shelf.chosen().map(|node| &node.path) == self.seek.as_ref();
        if self.seek.is_some()
            && self.shelf.get(&()).is_some_and(sought)
            && let Some(shelf) = self.shelf.get_mut(&(), cx)
            && let Some(row) = shelf.tree.selected()
        {
            self.seek = None;
            let rows = shelf.rows(page);
            shelf.sight.show_below(row, LEAD, rows, cx.now);
        }
    }
}
