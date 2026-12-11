//! Панель файлов в кадре: дерево или список найденного между шапкой и подвалом.

use std::path::Path;

use pepe_core::{Editor, Tree};

use crate::{
    files::file_ops::{self, view::TreeView},
    paint::{self, Canvas, Painter},
    search::prompt::Prompt,
};

/// Рисует панель файлов в части окна `layout.panel` кадра `pixels` шириной `stride`.
pub(crate) fn paint_panel(
    painter: &mut Painter,
    (pixels, stride, layout): (&mut [u32], usize, &paint::Layout),
    scale: f32,
    (prompt, tree, file_ops): (&Prompt, &Tree, &TreeView),
    head: paint::Head,
    (editor, found, browsing, drop_row): (Option<&Editor>, Option<&Path>, bool, Option<usize>),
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
    if prompt.listing() {
        let rows = prompt
            .hits()
            .iter()
            .map(|hit| (hit.label.as_str(), hit.path().unwrap_or(Path::new(""))));
        painter.list(&mut panel, scale, rows, prompt.hit(), prompt.hits_top());
    } else {
        let edit = file_ops::tree_edit(prompt.line(), file_ops, tree);
        let marks = paint::TreeMarks {
            shown,
            found,
            focused: browsing,
            drop: drop_row,
            cut: &file_ops.cut,
        };
        painter.tree(&mut panel, scale, (tree, edit), marks);
    }
    let mut panel = Canvas::new(pixels, stride, layout.panel);
    painter.header(&mut panel, scale, head);
    painter.footer(&mut panel, scale);
}
