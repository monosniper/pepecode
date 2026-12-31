//! Чтение каталогов дерева: раскрытых пользователем и перечитанных после изменений на диске.

use super::{Files, SPACE_ABOVE_SHARE, has_project, msg::FilesMsg, tree::TreeState};
use crate::{
    exec::{
        Cx,
        view::WorkRank,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    file_ops::view::NameField,
};
use pepe_core::{DiskEntry, visible_path};
use pepe_lib::infra::failure::Failure;
use pepe_ui::text::{Phrase, UiText, shown};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

impl Files {
    /// Читает каталог `dir`, отменяя прежнее его чтение. С `report_errors` (просьба пользователя)
    /// показывает значок работы и сообщает об ошибке; без него нечитаемый каталог просто пуст.
    pub(super) fn read_dir(&mut self, dir: PathBuf, report_errors: bool, cx: &mut Cx<Self>) {
        let listed_dir = dir.clone();
        let query = Query::new(WorkQueue::Reads, move |system| {
            let entries = system.list_dir(&listed_dir);

            entries.map_err(|error| {
                Failure::from(error).of(Phrase::OfFile(shown(visible_path(&listed_dir))))
            })
        });
        let query = query.in_slot(RequestSlot::for_file("dir", &dir));
        let query = if report_errors {
            query.shown(UiText::WorkListing, WorkRank::Requested)
        } else {
            query
        };
        cx.query(query, move |answer| FilesMsg::FolderContents {
            dir: dir.clone(),
            report_errors,
            answer,
        });
    }

    /// Перечитывает корень и все раскрытые каталоги.
    pub(super) fn reread_all(&mut self, cx: &mut Cx<Self>) {
        let Some(tree_state) = self.tree.get(&()).filter(|it| has_project(it)) else {
            return;
        };
        let open_folders = tree_state.tree.nodes().iter().filter(|node| node.open);
        let root = tree_state.tree.root().to_owned();
        let dirs: Vec<PathBuf> = [root]
            .into_iter()
            .chain(open_folders.map(|node| node.path.clone()))
            .collect();
        for dir in dirs {
            self.read_dir(dir, false, cx);
        }
    }

    /// Перечитывает показанные каталоги, ближайшие к путям `paths`; с `is_direct` - только те, в
    /// которых сами пути и лежат.
    pub(super) fn reread(&mut self, paths: &[PathBuf], is_direct: bool, cx: &mut Cx<Self>) {
        let Some(tree_state) = self.tree.get(&()).filter(|it| has_project(it)) else {
            return;
        };
        let root = tree_state.tree.root();
        let open_folders = tree_state.tree.nodes().iter().filter(|node| node.open);
        let shown_dirs: HashSet<&Path> = open_folders
            .map(|node| node.path.as_path())
            .chain([root])
            .collect();
        let max_levels = if is_direct { 1 } else { usize::MAX };
        let mut dirs: Vec<PathBuf> = Vec::new();
        for path in paths {
            let mut ancestors = path.ancestors().skip(1).take(max_levels);
            if let Some(dir) = ancestors.find(|dir| shown_dirs.contains(dir))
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
        report_errors: bool,
        answer: Answer<Result<Vec<DiskEntry>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let result = match answer {
            Answer::Fresh(result) | Answer::Cached(result) => result,
            Answer::Failed => Err(UiText::InternalError.into()),
        };
        let entries = match result {
            Ok(entries) => entries,
            Err(error) if report_errors => return cx.tell_failure(UiText::WorkListing, error),
            Err(_) => Vec::new(),
        };
        let (page, name_field) = (self.page(&cx.views()), cx.read::<NameField>(&()));
        let Some(tree_state) = self.tree.get_mut(&(), cx) else {
            return;
        };
        // Каталог, который успели свернуть, пока он читался, не меняется.
        let Some(unread_dirs) = tree_state.tree.list(&dir, entries) else {
            return;
        };
        let rows = tree_state.rows(page, name_field);
        tree_state.scroll.scroll_by(0.0, rows, cx.now);
        for dir in unread_dirs {
            self.read_dir(dir, false, cx);
        }
        self.expand_pending(cx);
        self.apply_pending_selection(cx);
    }

    /// Раскрывает и читает каталоги, которые ждали своих строк и уже есть в дереве.
    pub(super) fn expand_pending(&mut self, cx: &mut Cx<Self>) {
        let Some(tree_state) = self.tree.get(&()) else {
            return;
        };
        let folders_to_expand = &mut self.folders_to_expand;
        let nodes = tree_state.tree.nodes().iter().enumerate();
        let closed_rows =
            nodes.filter(|(_, it)| it.dir && !it.open && folders_to_expand.remove(&it.path));
        // Раскрытие само строк не добавляет, поэтому номера остаются верными.
        for row in closed_rows.map(|(row, _)| row).collect::<Vec<_>>() {
            let dir = (self.tree.get_mut(&(), cx))
                .and_then(|tree_state| tree_state.tree.toggle(row).map(Path::to_owned));
            if let Some(dir) = dir {
                self.read_dir(dir, false, cx);
            }
        }
    }

    /// Выбирает пути, которые ждали своих строк, и прокручивает дерево к тому, который просили
    /// показать.
    pub(super) fn apply_pending_selection(&mut self, cx: &mut Cx<Self>) {
        let Some(tree_state) = self.tree.get(&()) else {
            return;
        };
        let has_row = |path: &PathBuf| tree_state.row_of(path).is_some();
        if self.pending_selection.last().is_some_and(has_row) {
            let paths = std::mem::take(&mut self.pending_selection);
            if let Some(tree_state) = self.tree.get_mut(&(), cx) {
                tree_state.tree.choose_all(paths);
            }
        }
        let (page, name_field) = (self.page(&cx.views()), cx.read::<NameField>(&()));
        let is_target_selected = |tree_state: &TreeState| {
            tree_state.selected_node().map(|node| &node.path) == self.scroll_target.as_ref()
        };
        if self.scroll_target.is_some()
            && self.tree.get(&()).is_some_and(is_target_selected)
            && let Some(tree_state) = self.tree.get_mut(&(), cx)
            && let Some(row) = tree_state.tree.selected()
        {
            self.scroll_target = None;
            let rows = tree_state.rows(page, name_field);
            tree_state
                .scroll
                .show_below(row, SPACE_ABOVE_SHARE, rows, cx.now);
        }
    }
}
