//! Дерево: строки, выбор, место, поле имени среди строк; виды его.

use std::{collections::BTreeSet, path::PathBuf, time::Instant};

use pepe_core::Tree as Core;
use pepe_ui::draw::{
    Area as Field, Input, Look,
    pen::{TreeEdit, row_height, tree_field_spot, tree_node, tree_rows},
};

use super::{
    TREE_ACTS,
    view::{ExpandedFolders, FileTree, LineView, NameFieldPlace, TREE, TreeView},
};
use crate::{
    exec::{
        ComputeView, TrackingReader,
        input::Context,
        view::{Area, AreaKind, AreaView, KeyHandling, MoveAnimationXY, PlaceView, Point, Rect},
    },
    file_ops::view::{NameField, NamingView},
    widget::list::{ListScroll, Rows},
};

pub(super) struct Shelf {
    pub(super) tree: Core,
    pub(super) sight: ListScroll,
    pub(super) keys: bool,
    pub(super) found: Option<PathBuf>,
    pub(super) drop: Option<PathBuf>,
}

impl Shelf {
    pub(super) fn new(root: PathBuf) -> Self {
        Shelf {
            tree: Core::new(root),
            sight: ListScroll::default(),
            keys: false,
            found: None,
            drop: None,
        }
    }

    pub(super) fn rows(&self, page: f64) -> Rows<'static> {
        Rows::PartialLast {
            count: self.tree.nodes().len(),
            page,
        }
    }

    /// Выбранная строка.
    pub(super) fn chosen(&self) -> Option<&pepe_core::Node> {
        self.tree.nodes().get(self.tree.selected()?)
    }

    pub(super) fn row_of(&self, path: &std::path::Path) -> Option<usize> {
        self.tree.nodes().iter().position(|node| node.path == path)
    }

    /// Строка дерева, нарисованная в `now` в точке `at` его области.
    pub(super) fn under(
        &self,
        at: Point,
        area: Field,
        naming: Option<&NamingView>,
        (look, now): (&Look, Instant),
    ) -> Option<usize> {
        let edit = edit(&self.tree, naming);
        let size = (row_height(look.scale.ui), area.height);
        let count = tree_rows(self.tree.nodes().len(), edit);
        let line = self.sight.row_at(at.y, size, count, now)?;

        tree_node(edit, line)
    }
}

/// Сколько строк помещается в дерево высотой `height`.
pub(super) fn page(height: f64, look: &Look) -> f64 {
    height / row_height(look.scale.ui) as f64
}

/// Поле имени среди строк дерева; строки, которую переименовывают, нет - `None`.
pub(super) fn edit<'a>(tree: &Core, naming: Option<&'a NamingView>) -> Option<TreeEdit<'a>> {
    let naming = naming?;
    let row = (tree.nodes().iter()).position(|node| node.path == naming.target);
    let (at, depth) = match (naming.new, row) {
        (None, row) => (row?, tree.nodes()[row?].depth),
        (Some(_), Some(row)) => (row + 1, tree.nodes()[row].depth + 1),
        (Some(_), None) => (0, 0),
    };

    Some(TreeEdit {
        at,
        new: naming.new,
        depth,
        input: Input {
            text: &naming.text,
            caret: naming.caret,
            selection: naming.selection,
        },
        error: naming.error.as_deref(),
    })
}

impl ComputeView<ExpandedFolders> for Shelf {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> BTreeSet<PathBuf> {
        let open = self.tree.nodes().iter().filter(|node| node.open);

        open.map(|node| node.path.clone()).collect()
    }
}

impl ComputeView<FileTree> for Shelf {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> TreeView {
        let height = seen
            .place(&TREE)
            .map_or(0.0, |(_, place)| place.rect.height);
        let page = page(height, seen.look());
        let nodes = self.tree.nodes().iter().enumerate();
        let shown = nodes.skip(self.sight.top() as usize);
        let shown = shown.take(page.ceil() as usize + 1);

        TreeView {
            count: self.tree.nodes().len(),
            selected: self.tree.selected(),
            marked: self.tree.marked().len(),
            top: self.sight.top(),
            lines: shown
                .map(|(row, node)| LineView::new(node, self.tree.is_marked(row)))
                .collect(),
            keys: self.keys,
            found: self.found.clone(),
            drop: self.drop.clone(),
        }
    }
}

impl ComputeView<Area> for Shelf {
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

impl ComputeView<NameFieldPlace> for Shelf {
    /// Едет вместе с деревом.
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> Option<PlaceView> {
        let edit = edit(&self.tree, seen.read::<NameField>(&()))?;
        let (_, place) = seen.place(&TREE)?;
        let (area, scale) = (place.rect, seen.look().scale);
        let row = row_height(scale.ui) as f64;
        let spot = tree_field_spot(scale, area.width as usize, (edit.depth, 0)).rect;
        let y = (edit.at as f64 - self.sight.top()) * row + f64::from(spot.top);
        let rect = Rect::new(
            area.x + f64::from(spot.left),
            area.y + y,
            spot.width.into(),
            spot.height as f64,
        );

        Some(PlaceView {
            slide: MoveAnimationXY {
                x: None,
                y: self
                    .sight
                    .animation()
                    .map(|glide| glide.reversed_in_units(row)),
            },
            ..rect.into()
        })
    }
}
