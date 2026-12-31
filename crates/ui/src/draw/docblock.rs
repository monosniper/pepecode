//! Докблок, показанный оформленным текстом в рядах высокой строки: его раскладка, ссылки и
//! рисование.

use pepe_core::Editor;
use pepe_core::cells::column_at_cell;

use super::{DrawList, Face, Fit, Fonts, PixelRect, Rect, Row, Scale, UiStyle};
use crate::{
    draw::{
        canvas::blend,
        code::gutter::gutter_width,
        hover_card::{
            InfoStyle, RunStyle,
            text_layout::{InfoColors, TextLine, TextRun, TextSetter},
        },
    },
    markdown::BlockKind,
    syntax::HighlightKind,
    theme::{ITALIC, ROMAN},
};

/// Раскладывает блок в области шириной `width`: отступ от начала текста, ширина текста блока и
/// раскладка.
fn lay_out_block(
    editor: &Editor,
    block: &DocBlock,
    width: usize,
    (scale, fonts): (Scale, &Fonts),
) -> (f32, f32, BlockLayout) {
    let (indent, text_width) =
        indent_and_width(editor, block.head, width, (scale.ui, fonts.cell(scale)));
    let line_heights = (scale.line(Face::Doc), scale.line(Face::DocCode));
    let setter = TextSetter {
        fonts,
        scale,
        info_style: RENDERED,
    };
    let layout = BlockLayout::new(setter, block, text_width, line_heights);

    (indent, text_width, layout)
}

/// Сколько рядов редактора в области шириной `width` занимает оформленный блок.
pub fn rows(
    editor: &Editor,
    block: &DocBlock,
    width: usize,
    (scale, fonts): (Scale, &Fonts),
) -> usize {
    let (.., layout) = lay_out_block(editor, block, width, (scale, fonts));

    layout.lines(scale.line(Face::Code), scale.ui)
}

/// Раскладывает блок `block` с верхом `top` в области шириной `width`. Возвращает левый край блока
/// от края текста, ширину его текста, верх первого ряда и раскладку.
fn block_layout(
    (style, fonts): (&UiStyle, &Fonts),
    (editor, block): (&Editor, &DocBlock),
    (width, top): (usize, i32),
    scroll_left: f32,
) -> (f32, f32, f32, BlockLayout) {
    let ui = style.scale.ui;
    let height = editor.rows_of(block.head) * style.line();
    let (indent, text_width, layout) = lay_out_block(editor, block, width, (style.scale, fonts));
    let top_gap = (height as f32 - layout.height(ui)).max(0.0) / 2.0;
    let text_top = top as f32 + top_gap + (MARGIN + INSET + TOP_PAD) * ui;

    (indent - scroll_left, text_width, text_top, layout)
}

/// Ссылки оформленного блока `block` с верхом `top` в области `area`: место текста ссылки в области
/// и адрес.
pub fn links(
    (style, fonts): (&UiStyle, &Fonts),
    (editor, block): (&Editor, &DocBlock),
    (area, top): (PixelRect, i32),
    (gutter, scroll_left): (f32, f32),
) -> Vec<(Rect, String)> {
    let (left, _, text_top, layout) = block_layout(
        (style, fonts),
        (editor, block),
        (area.width, top),
        scroll_left,
    );
    let text_left = gutter as usize as f32 + left + LEFT * style.scale.ui;
    let mut links = Vec::new();
    for (row_top, height, runs) in &layout.rows {
        for run in runs {
            let RunStyle::Link(url) = &run.style else {
                continue;
            };
            let rect = Rect {
                left: text_left + run.x,
                top: (text_top + row_top) as i32,
                width: fonts.width(run.face, run.text.trim_end(), style.scale),
                height: *height,
            };
            links.push((rect, url.clone()));
        }
    }

    links
}

/// Рисует оформленный блок `block` поверх его рядов с верхом `top` в области `rect`: фон, линию
/// слева цветом комментария и текст посередине рядов.
pub fn paint(
    out: &mut DrawList,
    (style, fonts): (&UiStyle, &Fonts),
    (editor, block): (&Editor, &DocBlock),
    (rect, top): (PixelRect, i32),
    (gutter, scroll_left): (f32, f32),
    hovered: bool,
) {
    let (theme, ui, line) = (&style.theme, style.scale.ui, style.line());
    let comment = theme.syntax[HighlightKind::Comment.index()];
    let colors = InfoColors {
        plain: comment,
        strong: comment,
        fill: theme.active,
    };
    let height = editor.rows_of(block.head) * line;
    let second_row = top + line as i32;
    out.fill((0.0, gutter), second_row, height - line, theme.background);
    let (left, text_width, text_top, layout) = block_layout(
        (style, fonts),
        (editor, block),
        (rect.width, top),
        scroll_left,
    );
    let text_area = PixelRect {
        left: gutter as usize,
        top: 0,
        ..rect
    };
    out.viewport(text_area, |out| {
        out.fill((0.0, rect.width as f32), top, height, theme.background);
        let margin = style.scale.size(MARGIN);
        let (block_top, block_height) = (top + margin as i32, height.saturating_sub(2 * margin));
        // Блок под указателем подсвечен.
        if hovered {
            let (radius, right) = (HOVER_RADIUS * ui, left + text_width + (LEFT + RIGHT) * ui);
            out.fill((left, right - radius), block_top, block_height, theme.hover);
            out.round(
                (right - 2.0 * radius, right),
                (block_top, block_height),
                radius,
                theme.hover,
            );
        }
        let guide_color = blend(theme.background, comment, GUIDE_SHARE);
        out.fill(
            (left, left + GUIDE * ui),
            block_top,
            block_height,
            guide_color,
        );
        let text_left = left + LEFT * ui;
        let border = style.scale.size(1.0);
        for &(start, end) in &layout.code_boxes {
            let (box_top, box_height) = ((text_top + start) as i32, (end - start) as usize);
            let radius = CODE_BOX_RADIUS * ui;
            out.round(
                (text_left, text_left + text_width),
                (box_top, box_height),
                radius,
                theme.hair,
            );
            let inner_edges = (
                text_left + border as f32,
                text_left + text_width - border as f32,
            );
            let inner_vertical = (
                box_top + border as i32,
                box_height.saturating_sub(2 * border),
            );
            out.round(
                inner_edges,
                inner_vertical,
                radius - border as f32,
                theme.inset,
            );
        }
        for (row_top, row_height, runs) in &layout.rows {
            let edges = (text_left, text_left + text_width);
            let row = (edges, (text_top + row_top) as i32, *row_height);
            for run in runs {
                paint_run(out, (style, fonts), run, row, (RENDERED, colors));
            }
        }
    });
}

/// Рисует кусок описания в ряду `row`, между краями которого стоит строка.
pub(crate) fn paint_run(
    out: &mut DrawList,
    (style, fonts): (&UiStyle, &Fonts),
    run: &TextRun,
    ((left, right), top, height): Row,
    (info_style, colors): (InfoStyle, InfoColors),
) {
    let (theme, scale) = (&style.theme, style.scale);
    let x = left + run.x;
    let row = ((x, right + ROUNDING), top, height);
    let run_text = run.text.trim_end();
    let text = match run.style {
        RunStyle::Code | RunStyle::Block => {
            let faces = (run.face, info_style.body);

            fonts.code_in_text(
                faces,
                run_text,
                scale.row_frame(info_style.body, row),
                scale,
            )
        }
        _ => {
            let frame = scale.row_frame(run.face, row);

            fonts.label(run.face, run_text, frame, Fit::CutEnd, scale)
        }
    };
    let width = text.width();
    let (color, font_style) = match &run.style {
        RunStyle::Plain => (colors.plain, ROMAN),
        RunStyle::Strong => (colors.strong, ROMAN),
        RunStyle::Italic => (colors.plain, ITALIC),
        RunStyle::Code | RunStyle::Block => (theme.text, ROMAN),
        RunStyle::Link(_) => (theme.info, ROMAN),
    };
    if run.style == RunStyle::Code {
        let (padding, border) = (info_style.pad * scale.ui, scale.size(1.0));
        let background_rows = (top + border as i32, height.saturating_sub(2 * border));
        out.round(
            (x - padding, x + width + padding),
            background_rows,
            3.0 * scale.ui,
            colors.fill,
        );
    }
    out.text_runs(&text, |_| (color, font_style));
    if let RunStyle::Link(_) = &run.style {
        let underline_top = top + height as i32 - scale.size(2.0) as i32;
        out.fill((x, x + width), underline_top, scale.size(1.0), theme.info);
    }
}

/// Докблок файла: первая и последняя строка и его текст в разметке Markdown.
#[derive(Clone, Debug, PartialEq)]
pub struct DocBlock {
    pub head: usize,
    pub last: usize,
    pub text: String,
}

/// Размеры блока при масштабе 1 взяты из "Rendered view" IntelliJ IDEA (`DocRenderer`): поле
/// снаружи, поле внутри сверху и снизу, отступ текста от линии слева и от края справа, толщина
/// линии, скругление подложки под указателем справа.
pub(crate) const MARGIN: f32 = 4.0;
pub(crate) const INSET: f32 = 2.0;
pub(crate) const LEFT: f32 = 14.0;
pub(crate) const RIGHT: f32 = 12.0;
pub(crate) const GUIDE: f32 = 2.0;
pub(crate) const HOVER_RADIUS: f32 = 5.0;
/// Наименьшая и наибольшая ширина блока от начала текста, см. `DocRendererAppearanceSettings`.
pub const BLOCK_WIDTHS: (f32, f32) = (350.0, 680.0);
/// Наименьшая ширина текста блока.
const MIN_TEXT_WIDTH: f32 = 160.0;
/// Отступы разметки (CSS `DocRenderer` и `JBHtmlPane`): до первого абзаца (`body` 2 и абзац 4),
/// после последнего, между абзацами, между пунктами списка, поле блока кода сверху и снизу и его
/// скругление.
pub(crate) const TOP_PAD: f32 = 6.0;
const BOTTOM_PAD: f32 = 4.0;
const PARAGRAPH_GAP: f32 = 8.0;
const ITEM_GAP: f32 = 6.0;
const CODE_BOX_PAD: f32 = 10.0;
pub(crate) const CODE_BOX_RADIUS: f32 = 10.0;
/// Погрешность места куска: оно сложено из ширин соседей.
const ROUNDING: f32 = 0.5;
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

/// Разложенный блок: строки (верх от начала текста, высота, куски), блоки кода (верх и низ) и
/// высота текста.
pub(crate) struct BlockLayout {
    pub(crate) rows: Vec<(f32, usize, TextLine)>,
    pub(crate) code_boxes: Vec<(f32, f32)>,
    height: f32,
}

/// Зазор при масштабе 1 между блоком разметки `previous` и следующим за ним `kind` со строками
/// `lines`. Продолжение секции тегов - строка таблицы без названия - идёт вплотную.
fn gap(previous: &BlockKind, kind: &BlockKind, lines: &[TextLine]) -> f32 {
    match (previous, kind) {
        (BlockKind::Item(..), BlockKind::Item(..)) => ITEM_GAP,
        (BlockKind::Row(_), BlockKind::Row(_))
            if lines
                .first()
                .is_some_and(|line| line.iter().all(|run| run.x > 0.0)) =>
        {
            0.0
        }
        _ => PARAGRAPH_GAP,
    }
}

/// Отступ строки `head` от начала текста в пикселях и ширина текста блока в области шириной
/// `width`, если символ кода шириной `cell`.
pub(crate) fn indent_and_width(
    editor: &Editor,
    head: usize,
    width: usize,
    (scale, cell): (f32, f32),
) -> (f32, f32) {
    let gutter = gutter_width(editor, scale, cell);
    let line = editor
        .buffer()
        .line(head, 0..editor.buffer().line_len(head));
    let indentation = &line[..line.len() - line.trim_start().len()];
    let (_, cells) = column_at_cell(
        [indentation].into_iter(),
        usize::MAX,
        editor.indentation().tab_width,
    );
    let indent = cells as f32 * cell;
    let block_width = (width as f32 - gutter).clamp(BLOCK_WIDTHS.0 * scale, BLOCK_WIDTHS.1 * scale);
    let text_width = block_width - indent - (LEFT + RIGHT) * scale;

    (indent, text_width.max(MIN_TEXT_WIDTH * scale))
}

impl BlockLayout {
    /// Раскладывает блок `block` при ширине текста `text_width`. `text_height` и `code_height` -
    /// высота строки текста и кода.
    pub(crate) fn new(
        setter: TextSetter,
        block: &DocBlock,
        text_width: f32,
        (text_height, code_height): (usize, usize),
    ) -> Self {
        let scale = setter.scale.ui;
        let mut layout = BlockLayout {
            rows: Vec::new(),
            code_boxes: Vec::new(),
            height: 0.0,
        };
        let mut previous: Option<BlockKind> = None;
        for (kind, lines) in setter.lay_blocks(&block.text, text_width) {
            if let Some(previous) = &previous {
                layout.height += gap(previous, &kind, &lines) * scale;
            }
            let is_code = kind == BlockKind::Code;
            let top = layout.height;
            if is_code {
                layout.height += CODE_BOX_PAD * scale;
            }
            for runs in lines {
                let row_height = if is_code { code_height } else { text_height };
                layout.rows.push((layout.height, row_height, runs));
                layout.height += row_height as f32;
            }
            if is_code {
                layout.height += CODE_BOX_PAD * scale;
                layout.code_boxes.push((top, layout.height));
            }
            previous = Some(kind);
        }

        layout
    }

    /// Высота блока с полями в пикселях.
    pub(crate) fn height(&self, scale: f32) -> f32 {
        self.height + (2.0 * (MARGIN + INSET) + TOP_PAD + BOTTOM_PAD) * scale
    }

    /// Сколько рядов высотой `line` занимает блок. Не меньше двух, чтобы он выделялся среди строк
    /// кода.
    pub(crate) fn lines(&self, line: usize, scale: f32) -> usize {
        (self.height(scale).ceil() as usize).div_ceil(line).max(2)
    }
}
