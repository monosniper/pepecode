//! Состояние дерева файлов: строки, выбор, прокрутка, место поля имени среди строк; виды дерева.

use std::{collections::BTreeSet, path::PathBuf, time::Instant};

use pepe_core::Tree;
use pepe_ui::draw::{
    InputView, PixelRect, UiStyle,
    parts::{TreeEdit, is_error_row, row_height, tree_node, tree_row_field_layout, tree_rows},
};

use super::{
    TREE_ACTIONS,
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

    /// Всё, что показано в дереве: строки файлов, поле имени и его ошибка.
    pub(super) fn rows(&self, page: f64, name_field: Option<&NameFieldView>) -> Rows<'static> {
        let name_edit = tree_edit(&self.tree, name_field);

        Rows::PartialLast {
            count: tree_rows(self.tree.nodes().len(), name_edit),
            page,
        }
    }

    /// Только строки файлов: по ним ходит выбор.
    pub(super) fn node_rows(&self, page: f64) -> Rows<'static> {
        self.rows(page, None)
    }

    pub(super) fn selected_node(&self) -> Option<&pepe_core::Node> {
        self.tree.nodes().get(self.tree.selected()?)
    }

    pub(super) fn row_of(&self, path: &std::path::Path) -> Option<usize> {
        self.tree.nodes().iter().position(|node| node.path == path)
    }

    /// Ошибка имени под точкой `at` области дерева: её полный текст и строка, в которой она
    /// нарисована в `now`.
    pub(super) fn error_at(
        &self,
        at: Point,
        area: PixelRect,
        name_field: Option<&NameFieldView>,
        (style, now): (&UiStyle, Instant),
    ) -> Option<(String, Rect)> {
        let name_edit = tree_edit(&self.tree, name_field);
        let row_height = row_height(style.scale.ui);
        let count = tree_rows(self.tree.nodes().len(), name_edit);
        let mut rows = self.scroll.visible((row_height, area.height), count, now);
        let (_, top) = rows.find(|&(line, _)| is_error_row(name_edit, line))?;
        let rect = Rect::new(0.0, top.into(), area.width as f64, row_height as f64);

        let error = name_edit?.error?;

        rect.contains(at).then(|| (error.to_owned(), rect))
    }

    /// Номер строки дерева, нарисованной в `now` под точкой `at` его области.
    pub(super) fn row_at(
        &self,
        at: Point,
        area: PixelRect,
        name_field: Option<&NameFieldView>,
        (style, now): (&UiStyle, Instant),
    ) -> Option<usize> {
        let name_edit = tree_edit(&self.tree, name_field);
        let sizes = (row_height(style.scale.ui), area.height);
        let count = tree_rows(self.tree.nodes().len(), name_edit);
        let line = self.scroll.row_at(at.y, sizes, count, now)?;

        tree_node(name_edit, line)
    }
}

/// Сколько строк помещается в дерево высотой `height`.
pub(super) fn page(height: f64, style: &UiStyle) -> f64 {
    height / row_height(style.scale.ui) as f64
}

/// Поле имени и его место среди строк дерева; `None`, если поля нет или строка переименовываемого
/// файла ещё не появилась.
pub(super) fn tree_edit<'a>(
    tree: &Tree,
    name_field: Option<&'a NameFieldView>,
) -> Option<TreeEdit<'a>> {
    let name_field = name_field?;
    let row = (tree.nodes().iter()).position(|node| node.path == name_field.target);
    let (row_index, depth) = match (name_field.creates_folder, row) {
        (false, row) => (row?, tree.nodes()[row?].depth),
        (true, Some(row)) => (row + 1, tree.nodes()[row].depth + 1),
        (true, None) => (0, 0),
    };

    Some(TreeEdit {
        at: row_index,
        creates_folder: name_field.creates_folder,
        depth,
        input: InputView {
            text: &name_field.text,
            caret: name_field.caret,
            selection: name_field.selection,
            preedit: name_field.preedit,
        },
        error: name_field.error.as_deref(),
    })
}

impl ComputeView<ExpandedFolders> for TreeState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> BTreeSet<PathBuf> {
        let open_folders = self.tree.nodes().iter().filter(|node| node.open);

        open_folders.map(|node| node.path.clone()).collect()
    }
}

impl ComputeView<FileTree> for TreeState {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> FileTreeView {
        let height = views
            .place(&TREE)
            .map_or(0.0, |(_, place)| place.rect.height);
        let page = page(height, views.style());
        let nodes = self.tree.nodes().iter().enumerate();
        let visible_nodes = nodes.skip(self.scroll.top() as usize);
        let visible_nodes = visible_nodes.take(page.ceil() as usize + 1);

        FileTreeView {
            count: self.tree.nodes().len(),
            selected: self.tree.selected(),
            marked_count: self.tree.marked_nodes().len(),
            top: self.scroll.top(),
            lines: visible_nodes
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
            actions: TREE_ACTIONS,
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<NameFieldRect> for TreeState {
    /// Поле стоит в своей строке дерева и прокручивается вместе с ним.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<PlaceView> {
        let name_edit = tree_edit(&self.tree, views.read::<NameField>(&()))?;
        let (_, place) = views.place(&TREE)?;
        let (tree_rect, scale) = (place.rect, views.style().scale);
        let row_height = row_height(scale.ui) as f64;
        let field_rect =
            tree_row_field_layout(scale, tree_rect.width as usize, (name_edit.depth, 0)).rect;
        let y = (name_edit.at as f64 - self.scroll.top()) * row_height + f64::from(field_rect.top);
        let rect = Rect::new(
            tree_rect.x + f64::from(field_rect.left),
            tree_rect.y + y,
            field_rect.width.into(),
            field_rect.height as f64,
        );

        Some(PlaceView {
            animation: MoveAnimationXY {
                x: None,
                y: self
                    .scroll
                    .animation()
                    .map(|animation| animation.reversed_in_units(row_height)),
            },
            ..rect.into()
        })
    }
}
