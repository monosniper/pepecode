//! Дерево: строки, выбор, место, поле имени среди строк; виды его.

use std::{collections::BTreeSet, path::PathBuf, time::Instant};

use pepe_core::Tree;
use pepe_ui::draw::{
    InputView, PixelRect, UiStyle,
    parts::{TreeEdit, row_height, tree_node, tree_row_field_layout, tree_rows},
};

use super::{
    TREE_ACTS,
    view::{ExpandedFolders, FileTree, FileTreeView, NameFieldRect, TREE, TreeRowView},
};
use crate::{
    exec::{
        ComputeView, TrackingReader,
        input::Context,
        view::{Area, AreaKind, AreaView, KeyHandling, MoveAnimationXY, PlaceView, Point, Rect},
    },
    file_ops::view::{NameField, NameFieldView},
    widget::list::{ListScroll, Rows},
};

pub(super) struct TreeState {
    pub(super) tree: Tree,
    pub(super) scroll: ListScroll,
    pub(super) has_focus: bool,
    pub(super) revealed_path: Option<PathBuf>,
    pub(super) drop_target: Option<PathBuf>,
}

impl TreeState {
    pub(super) fn new(root: PathBuf) -> Self {
        TreeState {
            tree: Tree::new(root),
            scroll: ListScroll::default(),
            has_focus: false,
            revealed_path: None,
            drop_target: None,
        }
    }

    pub(super) fn rows(&self, page: f64) -> Rows<'static> {
        Rows::PartialLast {
            count: self.tree.nodes().len(),
            page,
        }
    }

    /// Выбранная строка.
    pub(super) fn selected_node(&self) -> Option<&pepe_core::Node> {
        self.tree.nodes().get(self.tree.selected()?)
    }

    pub(super) fn row_of(&self, path: &std::path::Path) -> Option<usize> {
        self.tree.nodes().iter().position(|node| node.path == path)
    }

    /// Строка дерева, нарисованная в `now` в точке `at` его области.
    pub(super) fn under(
        &self,
        at: Point,
        area: PixelRect,
        naming: Option<&NameFieldView>,
        (style, now): (&UiStyle, Instant),
    ) -> Option<usize> {
        let edit = tree_edit(&self.tree, naming);
        let size = (row_height(style.scale.ui), area.height);
        let count = tree_rows(self.tree.nodes().len(), edit);
        let line = self.scroll.row_at(at.y, size, count, now)?;

        tree_node(edit, line)
    }
}

/// Сколько строк помещается в дерево высотой `height`.
pub(super) fn page(height: f64, style: &UiStyle) -> f64 {
    height / row_height(style.scale.ui) as f64
}

/// Поле имени среди строк дерева; строки, которую переименовывают, нет - `None`.
pub(super) fn tree_edit<'a>(
    tree: &Tree,
    naming: Option<&'a NameFieldView>,
) -> Option<TreeEdit<'a>> {
    let naming = naming?;
    let row = (tree.nodes().iter()).position(|node| node.path == naming.target);
    let (at, depth) = match (naming.new_is_folder, row) {
        (None, row) => (row?, tree.nodes()[row?].depth),
        (Some(_), Some(row)) => (row + 1, tree.nodes()[row].depth + 1),
        (Some(_), None) => (0, 0),
    };

    Some(TreeEdit {
        at,
        new: naming.new_is_folder,
        depth,
        input: InputView {
            text: &naming.text,
            caret: naming.caret,
            selection: naming.selection,
        },
        error: naming.error.as_deref(),
    })
}

impl ComputeView<ExpandedFolders> for TreeState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> BTreeSet<PathBuf> {
        let open = self.tree.nodes().iter().filter(|node| node.open);

        open.map(|node| node.path.clone()).collect()
    }
}

impl ComputeView<FileTree> for TreeState {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> FileTreeView {
        let height = views
            .place(&TREE)
            .map_or(0.0, |(_, place)| place.rect.height);
        let page = page(height, views.style());
        let nodes = self.tree.nodes().iter().enumerate();
        let shown = nodes.skip(self.scroll.top() as usize);
        let shown = shown.take(page.ceil() as usize + 1);

        FileTreeView {
            count: self.tree.nodes().len(),
            selected: self.tree.selected(),
            marked: self.tree.marked_nodes().len(),
            top: self.scroll.top(),
            lines: shown
                .map(|(row, node)| TreeRowView::new(node, self.tree.is_marked(row)))
                .collect(),
            has_focus: self.has_focus,
            revealed_path: self.revealed_path.clone(),
            drop_target: self.drop_target.clone(),
        }
    }
}

impl ComputeView<Area> for TreeState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Tree,
                accepts_text: false,
                sees_unhandled: false,
            }),
            actions: TREE_ACTS,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<NameFieldRect> for TreeState {
    /// Едет вместе с деревом.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<PlaceView> {
        let edit = tree_edit(&self.tree, views.read::<NameField>(&()))?;
        let (_, place) = views.place(&TREE)?;
        let (area, scale) = (place.rect, views.style().scale);
        let row = row_height(scale.ui) as f64;
        let spot = tree_row_field_layout(scale, area.width as usize, (edit.depth, 0)).rect;
        let y = (edit.at as f64 - self.scroll.top()) * row + f64::from(spot.top);
        let rect = Rect::new(
            area.x + f64::from(spot.left),
            area.y + y,
            spot.width.into(),
            spot.height as f64,
        );

        Some(PlaceView {
            animation: MoveAnimationXY {
                x: None,
                y: self
                    .scroll
                    .animation()
                    .map(|glide| glide.reversed_in_units(row)),
            },
            ..rect.into()
        })
    }
}
