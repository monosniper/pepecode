//! Панель файлов в кадре: дерево или список найденного между шапкой и подвалом.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use pepe_core::{Editor, Tree};

use crate::{
    files::file_ops::{self, FileOps},
    paint::{self, Canvas, Painter},
    search::prompt::Finder,
};

/// Рисует панель файлов в части окна `layout.panel` кадра `pixels` шириной `stride`.
pub(super) fn paint_panel(
    painter: &mut Painter,
    (pixels, stride, layout): (&mut [u32], usize, &paint::Layout),
    scale: f32,
    (find, tree, file_ops): (&Finder, &Tree, &FileOps),
    head: paint::Head,
    (editor, found, browsing, reviewed, drop_row): (
        Option<&Editor>,
        Option<&Path>,
        bool,
        &HashSet<PathBuf>,
        Option<usize>,
    ),
) {
    // Дерево и список занимают панель между шапкой и подвалом.
    let above = match head.segments.is_empty() {
        true => 0,
        false => paint::footer_height(scale),
    };
    let below = paint::footer_height(scale);
    let inner = paint::Area {
        top: layout.panel.top + above,
        height: layout.panel.height.saturating_sub(above + below),
        ..layout.panel
    };
    let mut panel = Canvas::new(pixels, stride, inner);
    let shown = editor.map(|editor| editor.buffer().path());
    if find.listing {
        let rows = find
            .hits
            .iter()
            .map(|hit| (hit.label.as_str(), hit.path().unwrap_or(Path::new(""))));
        painter.list(&mut panel, scale, rows, find.hit, find.hits_scroll.top());
    } else {
        let edit = file_ops::tree_edit(find.prompt.as_ref(), file_ops, tree);
        let marks = paint::TreeMarks {
            shown,
            found,
            focused: browsing,
            changed: reviewed,
            drop: drop_row,
            cut: file_ops.cut(),
        };
        painter.tree(&mut panel, scale, (tree, edit), marks);
    }
    let mut panel = Canvas::new(pixels, stride, layout.panel);
    painter.header(&mut panel, scale, head);
    painter.footer(&mut panel, scale);
}
