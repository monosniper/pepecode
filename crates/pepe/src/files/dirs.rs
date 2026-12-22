//! Чтение каталогов дерева и раскрытие папки при перетаскивании.

use super::msg::FilesMsg;
use super::tree::TreeState;
use super::{Files, SPACE_ABOVE_SHARE, has_project};
use crate::{
    exec::{
        Cx,
        view::WorkIndicator,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    status::msg::StatusMsg,
};
use pepe_core::DiskEntry;
use pepe_lib::infra::panics::NOTICE;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Чтение каталогов.
impl Files {
    /// Читает каталог `dir`; прежнее его чтение больше не ждут. `loud` - просьба пользователя:
    /// значок работы и отказ словами, иначе нечитаемый каталог пуст.
    pub(super) fn read_dir(&mut self, dir: PathBuf, loud: bool, cx: &mut Cx<Self>) {
        let of = dir.clone();
        let query = Query::new(WorkQueue::Reads, move |system| {
            let read = system.list_dir(&of);

            read.map_err(|error| format!("{}: {error}", of.display()))
        });
        let query = query.in_slot(RequestSlot::for_file("dir", &dir));
        let query = if loud {
            query.indicator(WorkIndicator::Listing)
        } else {
            query
        };
        cx.query(query, move |answer| FilesMsg::FolderContents {
            dir: dir.clone(),
            report_errors: loud,
            answer,
        });
    }

    /// Корень и раскрытые каталоги - заново.
    pub(super) fn reread_all(&mut self, cx: &mut Cx<Self>) {
        let Some(shelf) = self.tree.get(&()).filter(|it| has_project(it)) else {
            return;
        };
        let open = shelf.tree.nodes().iter().filter(|node| node.open);
        let root = shelf.tree.root().to_owned();
        let dirs: Vec<PathBuf> = [root]
            .into_iter()
            .chain(open.map(|node| node.path.clone()))
            .collect();
        for dir in dirs {
            self.read_dir(dir, false, cx);
        }
    }

    /// Заново - показанные каталоги, ближайшие к путям `paths`; с `direct` - только те, в которых
    /// пути лежат.
    pub(super) fn reread(&mut self, paths: &[PathBuf], direct: bool, cx: &mut Cx<Self>) {
        let Some(shelf) = self.tree.get(&()).filter(|it| has_project(it)) else {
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
            self.read_dir(dir, false, cx);
        }
    }

    pub(super) fn apply_folder_contents(
        &mut self,
        dir: PathBuf,
        loud: bool,
        answer: Answer<Result<Vec<DiskEntry>, String>>,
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
        let Some(shelf) = self.tree.get_mut(&(), cx) else {
            return;
        };
        // Каталог, свёрнутый, пока читался, не трогается.
        let Some(unread) = shelf.tree.list(&dir, entries) else {
            return;
        };
        let rows = shelf.rows(page);
        shelf.scroll.scroll_by(0.0, rows, cx.now);
        for dir in unread {
            self.read_dir(dir, false, cx);
        }
        self.expand_pending(cx);
        self.apply_pending_selection(cx);
    }

    /// Каталоги, ждущие раскрытия, которые уже есть в дереве, раскрываются и читаются.
    pub(super) fn expand_pending(&mut self, cx: &mut Cx<Self>) {
        let Some(shelf) = self.tree.get(&()) else {
            return;
        };
        let unfold = &mut self.folders_to_expand;
        let nodes = shelf.tree.nodes().iter().enumerate();
        let waited = nodes.filter(|(_, it)| it.dir && !it.open && unfold.remove(&it.path));
        // Раскрытие строк не добавляет: номера остаются.
        for row in waited.map(|(row, _)| row).collect::<Vec<_>>() {
            let dir = (self.tree.get_mut(&(), cx))
                .and_then(|shelf| shelf.tree.toggle(row).map(Path::to_owned));
            if let Some(dir) = dir {
                self.read_dir(dir, false, cx);
            }
        }
    }

    /// Ждавшие своих строк выбраны, к показываемой дерево прокручено.
    pub(super) fn apply_pending_selection(&mut self, cx: &mut Cx<Self>) {
        let Some(shelf) = self.tree.get(&()) else {
            return;
        };
        let there = |path: &PathBuf| shelf.row_of(path).is_some();
        if self.pending_selection.last().is_some_and(there) {
            let chosen = std::mem::take(&mut self.pending_selection);
            if let Some(shelf) = self.tree.get_mut(&(), cx) {
                shelf.tree.choose_all(chosen);
            }
        }
        let page = self.page(&cx.views());
        let sought = |shelf: &TreeState| {
            shelf.selected_node().map(|node| &node.path) == self.scroll_target.as_ref()
        };
        if self.scroll_target.is_some()
            && self.tree.get(&()).is_some_and(sought)
            && let Some(shelf) = self.tree.get_mut(&(), cx)
            && let Some(row) = shelf.tree.selected()
        {
            self.scroll_target = None;
            let rows = shelf.rows(page);
            shelf
                .scroll
                .show_below(row, SPACE_ABOVE_SHARE, rows, cx.now);
        }
    }
}
