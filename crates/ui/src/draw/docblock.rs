//! Оформленное описание: докблок в рядах высокой строки и куски его текста.

use pepe_core::Editor;
use pepe_core::cells::column_at_cell;

use super::{DrawList, Face, Fonts, Item, PixelRect, Rect, Scale, UiStyle};
use crate::{
    draw::{
        canvas::blend,
        code::gutter::{digits, gutter_width},
        hover_card::{
            InfoStyle, RunStyle,
            text_layout::{InfoColors, TextRun, TextSetter},
        },
    },
    markdown::BlockKind,
    syntax::HighlightKind,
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
    let laid = BlockLayout::new(&mut TextSetter(&mut width), block, room, lines, scale.ui);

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
fn block_layout(
    (style, fonts): (&UiStyle, &Fonts),
    (editor, block): (&Editor, &DocBlock),
    (width, top): (usize, i32),
    shift: f32,
) -> (f32, f32, f32, BlockLayout) {
    let ui = style.scale.ui;
    let height = editor.rows_of(block.head) * style.line();
    let (indent, room, laid) = lay(editor, block, width, (style.scale, fonts));
    let spare = (height as f32 - laid.height(ui)).max(0.0) / 2.0;
    let origin = top as f32 + spare + (MARGIN + INSET + TOP_PAD) * ui;

    (indent - shift, room, origin, laid)
}

/// Ссылки оформленного блока `block` с верхом `top` в области `within`: место текста ссылки в
/// области и адрес.
pub fn links(
    (style, fonts): (&UiStyle, &Fonts),
    (editor, block): (&Editor, &DocBlock),
    (within, top): (PixelRect, i32),
    (gutter, shift): (f32, f32),
) -> Vec<(Rect, String)> {
    let (left, _, origin, laid) =
        block_layout((style, fonts), (editor, block), (within.width, top), shift);
    let x = gutter as usize as f32 + left + LEFT * style.scale.ui;
    let mut found = Vec::new();
    for (from, tall, pieces) in &laid.rows {
        for piece in pieces {
            let RunStyle::Link(url) = &piece.style else {
                continue;
            };
            let rect = Rect {
                left: x + piece.x,
                top: (origin + from) as i32,
                width: fonts.width(piece.face, piece.text.trim_end(), style.scale),
                height: *tall,
            };
            found.push((rect, url.clone()));
        }
    }

    found
}

/// Оформленный блок `block` поверх своих рядов с верхом `top` в области `rect`: фон, линия слева
/// цветом комментария, текст посередине рядов.
pub fn paint(
    out: &mut DrawList,
    (style, fonts): (&UiStyle, &Fonts),
    (editor, block): (&Editor, &DocBlock),
    (rect, top): (PixelRect, i32),
    (gutter, shift): (f32, f32),
    hovered: bool,
) {
    let (theme, ui, line) = (&style.theme, style.scale.ui, style.line());
    let comment = theme.syntax[HighlightKind::Comment.index()];
    let ink = InfoColors {
        plain: comment,
        strong: comment,
        fill: theme.active,
    };
    let height = editor.rows_of(block.head) * line;
    let below = top + line as i32;
    out.fill((0.0, gutter), below, height - line, theme.background);
    let (left, room, origin, laid) =
        block_layout((style, fonts), (editor, block), (rect.width, top), shift);
    let sheet = PixelRect {
        left: gutter as usize,
        top: 0,
        ..rect
    };
    out.part(sheet, |out| {
        out.fill((0.0, rect.width as f32), top, height, theme.background);
        let margin = style.scale.size(MARGIN);
        let (filled, tall) = (top + margin as i32, height.saturating_sub(2 * margin));
        // Блок под указателем - на подложке.
        if hovered {
            let (arc, right) = (ARC * ui, left + room + (LEFT + RIGHT) * ui);
            out.fill((left, right - arc), filled, tall, theme.hover);
            out.round((right - 2.0 * arc, right), (filled, tall), arc, theme.hover);
        }
        let guide = blend(theme.background, comment, GUIDE_SHARE);
        out.fill((left, left + GUIDE * ui), filled, tall, guide);
        let x = left + LEFT * ui;
        let ring = style.scale.size(1.0);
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
                piece(out, (style, fonts), it, at, (RENDERED, ink));
            }
        }
    });
}

/// Кусок описания от левого края строки `left` в ряду с верхом `row` и высотой `line`.
pub(crate) fn piece(
    out: &mut DrawList,
    (style, fonts): (&UiStyle, &Fonts),
    piece: &TextRun,
    (left, row, line): (f32, i32, usize),
    (prose, ink): (InfoStyle, InfoColors),
) {
    let (theme, scale) = (&style.theme, style.scale);
    let laid = fonts.lay(piece.face, piece.text.trim_end(), scale);
    let (mut x, width) = (left + piece.x, laid.width());
    let (color, font_style) = match &piece.style {
        RunStyle::Plain => (ink.plain, ROMAN),
        RunStyle::Strong => (ink.strong, ROMAN),
        RunStyle::Italic => (ink.plain, ITALIC),
        RunStyle::Code | RunStyle::Block => (theme.text, ROMAN),
        RunStyle::Link(_) => (theme.info, ROMAN),
    };
    if piece.style == RunStyle::Code {
        let (pad, hair) = (prose.pad * scale.ui, scale.size(1.0));
        let place = (row + hair as i32, line.saturating_sub(2 * hair));
        out.round((x, x + width + 2.0 * pad), place, 3.0 * scale.ui, ink.fill);
        x += pad;
    }
    out.push(Item::Text {
        line: laid,
        at: (x, scale.centered(piece.face, row, line)),
        color,
        font_style,
        tint: None,
    });
    if let RunStyle::Link(_) = &piece.style {
        let under = row + line as i32 - scale.size(2.0) as i32;
        out.fill((x, x + width), under, scale.size(1.0), theme.info);
    }
}

/// Докблок файла: первая и последняя строка и его разметка Markdown.
#[derive(Clone, Debug, PartialEq)]
pub struct DocBlock {
    pub head: usize,
    pub last: usize,
    pub text: String,
}

/// Блок при масштабе 1 по "Rendered view" IntelliJ IDEA (`DocRenderer`): поле снаружи и
/// внутри сверху и снизу, текст от линии слева и до края справа, толщина линии, скругление
/// подложки под указателем справа.
pub(crate) const MARGIN: f32 = 4.0;
pub(crate) const INSET: f32 = 2.0;
pub(crate) const LEFT: f32 = 14.0;
pub(crate) const RIGHT: f32 = 12.0;
pub(crate) const GUIDE: f32 = 2.0;
pub(crate) const ARC: f32 = 5.0;
/// Ширина блока от начала текста: ширина области текста в этих пределах
/// (`DocRendererAppearanceSettings`).
pub const WIDTH: (f32, f32) = (350.0, 680.0);
/// Наименьшая ширина текста блока.
const NARROW: f32 = 160.0;
/// Разметка блока (CSS `DocRenderer` и `JBHtmlPane`): до первого абзаца (`body` 2 и абзац 4),
/// после последнего, между абзацами, между пунктами списка; поле блока кода сверху и снизу и
/// его скругление.
pub(crate) const TOP_PAD: f32 = 6.0;
const BOTTOM_PAD: f32 = 4.0;
const PARAGRAPH: f32 = 8.0;
const ITEM: f32 = 6.0;
const BOX: f32 = 10.0;
pub(crate) const BOX_ARC: f32 = 10.0;
/// Доля цвета комментария в линии слева: `DOC_COMMENT_GUIDE` к `DOC_COMMENT` схемы Dark.
pub(crate) const GUIDE_SHARE: u32 = 0x66;
/// Начертания и отступы текста блока: `ul` 10, `ol` 20, код в строке `padding: 1px 4px`,
/// блок кода `padding: 10px 13px`, название секции тегов `padding-right: 5px`.
pub(crate) const RENDERED: InfoStyle = InfoStyle {
    body: Face::Doc,
    strong: Face::DocStrong,
    code: Face::DocCode,
    bullet: 10.0,
    number: 20.0,
    pad: 4.0,
    block: 13.0,
    cell: 5.0,
};

/// Разложенный блок: строки (верх от начала текста, высота, куски), блоки кода (верх и низ)
/// и высота текста.
pub(crate) struct BlockLayout {
    pub(crate) rows: Vec<(f32, usize, Vec<TextRun>)>,
    pub(crate) boxes: Vec<(f32, f32)>,
    height: f32,
}

/// Зазор перед блоком разметки `kind` со строками `lines` после блока `prev` при масштабе 1.
/// Продолжение секции тегов (строка таблицы без названия) - вплотную.
fn gap(prev: &BlockKind, kind: &BlockKind, lines: &[Vec<TextRun>]) -> f32 {
    match (prev, kind) {
        (BlockKind::Item(..), BlockKind::Item(..)) => ITEM,
        (BlockKind::Row(_), BlockKind::Row(_))
            if lines
                .first()
                .is_some_and(|line| line.iter().all(|piece| piece.x > 0.0)) =>
        {
            0.0
        }
        _ => PARAGRAPH,
    }
}

/// Отступ строки `head` от начала текста в пикселях и ширина текста блока в области шириной
/// `width` при ширине символа `cell`.
pub(crate) fn span(
    editor: &Editor,
    head: usize,
    width: usize,
    (scale, cell): (f32, f32),
) -> (f32, f32) {
    let gutter = gutter_width(digits(editor), scale, cell);
    let line = editor
        .buffer()
        .line(head, 0..editor.buffer().line_len(head));
    let lead = &line[..line.len() - line.trim_start().len()];
    let (_, cells) = column_at_cell([lead].into_iter(), usize::MAX);
    let indent = cells as f32 * cell;
    let area = (width as f32 - gutter).clamp(WIDTH.0 * scale, WIDTH.1 * scale);
    let room = area - indent - (LEFT + RIGHT) * scale;

    (indent, room.max(NARROW * scale))
}

impl BlockLayout {
    /// Строки блока `block` с их верхом и блоки кода при ширине текста `room`; `text` и `code` -
    /// высота строки текста и кода.
    pub(crate) fn new(
        setter: &mut TextSetter,
        block: &DocBlock,
        room: f32,
        (text, code): (usize, usize),
        scale: f32,
    ) -> Self {
        let mut laid = BlockLayout {
            rows: Vec::new(),
            boxes: Vec::new(),
            height: 0.0,
        };
        let mut prev: Option<BlockKind> = None;
        for (kind, lines) in setter.lay_blocks(&block.text, room, scale, RENDERED) {
            if let Some(prev) = &prev {
                laid.height += gap(prev, &kind, &lines) * scale;
            }
            let boxed = kind == BlockKind::Code;
            let top = laid.height;
            if boxed {
                laid.height += BOX * scale;
            }
            for pieces in lines {
                let tall = if boxed { code } else { text };
                laid.rows.push((laid.height, tall, pieces));
                laid.height += tall as f32;
            }
            if boxed {
                laid.height += BOX * scale;
                laid.boxes.push((top, laid.height));
            }
            prev = Some(kind);
        }

        laid
    }

    /// Высота блока с полями в пикселях.
    pub(crate) fn height(&self, scale: f32) -> f32 {
        self.height + (2.0 * (MARGIN + INSET) + TOP_PAD + BOTTOM_PAD) * scale
    }

    /// Сколько рядов высотой `line` занимает блок: не меньше двух, чтобы его было видно отдельным
    /// от строк кода.
    pub(crate) fn lines(&self, line: usize, scale: f32) -> usize {
        (self.height(scale).ceil() as usize).div_ceil(line).max(2)
    }
}
