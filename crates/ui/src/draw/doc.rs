//! Оформленное описание: докблок в рядах высокой строки и куски его текста.

use pepe_core::Editor;

use super::{Area, Display, DocBlock, Face, Fonts, Item, Look, Rect, Scale};
use crate::{
    draw::base::{
        blend,
        lang::{
            doc::{
                ARC, BOX_ARC, BlockLayout, GUIDE, GUIDE_SHARE, HEAD, INSET, LEFT, MARGIN, RENDERED,
                RIGHT, span,
            },
            info::{InfoColors, InfoStyle, Look as PieceLook, Piece, Setter},
        },
    },
    syntax::Class,
    theme::{ITALIC, ROMAN},
};

/// Отступ блока от начала текста, ширина его текста и раскладка в области шириной `width`.
fn lay(
    editor: &Editor,
    block: &DocBlock,
    width: usize,
    (scale, fonts): (Scale, &Fonts),
) -> (f32, f32, BlockLayout) {
    let (indent, room) = span(editor, block.head, width, (scale.ui, fonts.cell(scale)));
    let lines = (scale.line(Face::Doc), scale.line(Face::DocCode));
    let mut width = |face, text: &str, _| fonts.width(face, text, scale);
    let laid = BlockLayout::new(&mut Setter(&mut width), block, room, lines, scale.ui);

    (indent, room, laid)
}

/// Сколько рядов редактора `editor` в области шириной `width` занимает оформленный блок.
pub fn rows(
    editor: &Editor,
    block: &DocBlock,
    width: usize,
    (scale, fonts): (Scale, &Fonts),
) -> usize {
    let (.., laid) = lay(editor, block, width, (scale, fonts));

    laid.lines(scale.line(Face::Code), scale.ui)
}

/// Блок `block` с верхом `top` в области шириной `width`, считая от края текста: левый край
/// блока, ширина текста, верх первого ряда текста и раскладка.
fn sheet(
    (look, fonts): (&Look, &Fonts),
    (editor, block): (&Editor, &DocBlock),
    (width, top): (usize, i32),
    shift: f32,
) -> (f32, f32, f32, BlockLayout) {
    let ui = look.scale.ui;
    let height = editor.rows_of(block.head) * look.line();
    let (indent, room, laid) = lay(editor, block, width, (look.scale, fonts));
    let spare = (height as f32 - laid.height(ui)).max(0.0) / 2.0;
    let origin = top as f32 + spare + (MARGIN + INSET + HEAD) * ui;

    (indent - shift, room, origin, laid)
}

/// Ссылки оформленного блока `block` с верхом `top` в области `area`: место текста ссылки в
/// области и адрес.
pub fn links(
    (look, fonts): (&Look, &Fonts),
    (editor, block): (&Editor, &DocBlock),
    (area, top): (Area, i32),
    (gutter, shift): (f32, f32),
) -> Vec<(Rect, String)> {
    let (left, _, origin, laid) = sheet((look, fonts), (editor, block), (area.width, top), shift);
    let x = gutter as usize as f32 + left + LEFT * look.scale.ui;
    let mut found = Vec::new();
    for (from, tall, pieces) in &laid.rows {
        for piece in pieces {
            let PieceLook::Link(url) = &piece.look else {
                continue;
            };
            let rect = Rect {
                left: x + piece.x,
                top: (origin + from) as i32,
                width: fonts.width(piece.face, piece.text.trim_end(), look.scale),
                height: *tall,
            };
            found.push((rect, url.clone()));
        }
    }

    found
}

/// Оформленный блок `block` поверх своих рядов с верхом `top` в области `area`: фон, линия слева
/// цветом комментария, текст посередине рядов.
pub fn paint(
    out: &mut Display,
    (look, fonts): (&Look, &Fonts),
    (editor, block): (&Editor, &DocBlock),
    (area, top): (Area, i32),
    (gutter, shift): (f32, f32),
    lit: bool,
) {
    let (theme, ui, line) = (&look.theme, look.scale.ui, look.line());
    let comment = theme.syntax[Class::Comment.index()];
    let ink = InfoColors {
        plain: comment,
        strong: comment,
        fill: theme.active,
    };
    let height = editor.rows_of(block.head) * line;
    let below = top + line as i32;
    out.fill((0.0, gutter), below, height - line, theme.background);
    let (left, room, origin, laid) =
        sheet((look, fonts), (editor, block), (area.width, top), shift);
    let sheet = Area {
        left: gutter as usize,
        top: 0,
        ..area
    };
    out.part(sheet, |out| {
        out.fill((0.0, area.width as f32), top, height, theme.background);
        let margin = look.scale.size(MARGIN);
        let (filled, tall) = (top + margin as i32, height.saturating_sub(2 * margin));
        // Блок под указателем - на подложке.
        if lit {
            let (arc, right) = (ARC * ui, left + room + (LEFT + RIGHT) * ui);
            out.fill((left, right - arc), filled, tall, theme.hover);
            out.round((right - 2.0 * arc, right), (filled, tall), arc, theme.hover);
        }
        let guide = blend(theme.background, comment, GUIDE_SHARE);
        out.fill((left, left + GUIDE * ui), filled, tall, guide);
        let x = left + LEFT * ui;
        let ring = look.scale.size(1.0);
        for &(from, to) in &laid.boxes {
            let (high, tall) = ((origin + from) as i32, (to - from) as usize);
            let arc = BOX_ARC * ui;
            out.round((x, x + room), (high, tall), arc, theme.hair);
            let inner = (x + ring as f32, x + room - ring as f32);
            let place = (high + ring as i32, tall.saturating_sub(2 * ring));
            out.round(inner, place, arc - ring as f32, theme.inset);
        }
        for (from, tall, pieces) in &laid.rows {
            let at = (x, (origin + from) as i32, *tall);
            for it in pieces {
                piece(out, (look, fonts), it, at, (RENDERED, ink));
            }
        }
    });
}

/// Кусок описания от левого края строки `left` в ряду с верхом `row` и высотой `line`.
pub(crate) fn piece(
    out: &mut Display,
    (look, fonts): (&Look, &Fonts),
    piece: &Piece,
    (left, row, line): (f32, i32, usize),
    (prose, ink): (InfoStyle, InfoColors),
) {
    let (theme, scale) = (&look.theme, look.scale);
    let laid = fonts.lay(piece.face, piece.text.trim_end(), scale);
    let (mut x, width) = (left + piece.x, laid.width());
    let (color, slant) = match &piece.look {
        PieceLook::Plain => (ink.plain, ROMAN),
        PieceLook::Strong => (ink.strong, ROMAN),
        PieceLook::Italic => (ink.plain, ITALIC),
        PieceLook::Code | PieceLook::Block => (theme.text, ROMAN),
        PieceLook::Link(_) => (theme.info, ROMAN),
    };
    if piece.look == PieceLook::Code {
        let (pad, hair) = (prose.pad * scale.ui, scale.size(1.0));
        let place = (row + hair as i32, line.saturating_sub(2 * hair));
        out.round((x, x + width + 2.0 * pad), place, 3.0 * scale.ui, ink.fill);
        x += pad;
    }
    out.push(Item::Text {
        line: laid,
        at: (x, scale.centered(piece.face, row, line)),
        color,
        slant,
        tint: None,
    });
    if let PieceLook::Link(_) = &piece.look {
        let under = row + line as i32 - scale.size(2.0) as i32;
        out.fill((x, x + width), under, scale.size(1.0), theme.info);
    }
}
