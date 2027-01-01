//! Карточка подсказки о слове под указателем: замечание, код на утопленной подложке во всю ширину
//! карточки и описание в разметке Markdown.

pub(crate) mod text_layout;
mod words;

use std::sync::Arc;

pub use words::{CardWord, WordSource};

use super::{
    Face, Fit, Fonts, Icon, Label, LineColors, Paragraph, Rect, Scale, Size, UiStyle,
    parts::Painter,
};
use crate::{
    draw::{
        FILL_ACTIVE, FloatingShape, PixelRect,
        canvas::blend,
        hover_card::text_layout::{
            CodeLine, InfoColors, TextLine, TextRun, TextSetter, code_lines,
        },
        overlays::anchor_by,
    },
    syntax::Span,
};

/// Часть карточки: замечание (текст и сколько в нём строк), код или описание (строки из кусков).
enum CardPart {
    Diag(String, usize),
    Code(Vec<CodeRow>),
    Doc(Vec<TextLine>),
}

/// Строка кода карточки: сама или кусок перенесённой.
struct CodeRow {
    line: CodeLine,
    source: Arc<CodeSource>,
}

/// Строка кода до переноса: её номер среди строк подсказки, текст и цвета.
struct CodeSource {
    row: usize,
    text: String,
    colors: Arc<[Span]>,
}

/// Блок содержимого карточки до раскладки.
enum CardBlock<'a> {
    /// Строка кода и её номер среди строк подсказки.
    Code(usize, &'a InfoRow<'a>),
    /// Строки описания, идущие подряд: таблица и блок кода Markdown видны только в них вместе.
    Doc(String),
}

/// Собирает строки `rows` в блоки; описание без текста пропускается.
fn card_blocks<'a>(rows: &'a [InfoRow<'a>]) -> Vec<CardBlock<'a>> {
    let blocks = rows.chunk_by(|row, next| !row.code && !next.code);
    let mut next_row = 0;

    blocks
        .filter_map(|block| {
            let row_index = next_row;
            next_row += block.len();
            match block {
                [row] if row.code => Some(CardBlock::Code(row_index, row)),
                block => {
                    let doc: String = block.iter().flat_map(|row| [row.text, "\n"]).collect();

                    (!doc.trim().is_empty()).then_some(CardBlock::Doc(doc))
                }
            }
        })
        .collect()
}

impl CardPart {
    /// Поля части над строками и под ними, вместе, и высота строки.
    fn sizes(&self, scale: Scale) -> (usize, usize) {
        let padding = 2 * (PADDING.0 * scale.ui) as usize;

        match self {
            CardPart::Diag(..) => (padding + scale.size(1.0), scale.size(DIAG_LINE_HEIGHT)),
            CardPart::Code(_) => (padding, scale.line(Face::Mono)),
            CardPart::Doc(_) => (padding + scale.size(4.0), scale.line(Face::Body)),
        }
    }

    fn height(&self, scale: Scale) -> usize {
        let (padding, line_height) = self.sizes(scale);
        let lines = match self {
            CardPart::Diag(_, row_count) => *row_count,
            CardPart::Code(code) => code.len(),
            CardPart::Doc(lines) => lines.len(),
        };

        padding + lines * line_height
    }
}

/// Разложенная карточка: части и её размер.
pub struct HoverCard {
    parts: Vec<CardPart>,
    pub width: f32,
    pub height: usize,
}

impl HoverCard {
    /// Раскладывает строки `rows` и замечание `problem` (текст и ошибка ли это) в карточку для
    /// области размера `(area_width, area_height)`. Описание и замечание не шире 580, а код занимает
    /// столько, сколько нужно самой длинной строке, но не дальше края области. Строк видно столько,
    /// сколько помещается по высоте. Если показать нечего, возвращает `None`.
    pub fn lay(
        rows: &[InfoRow],
        problem: Option<(&str, bool)>,
        (area_width, area_height): (usize, usize),
        (scale, fonts): (Scale, &Fonts),
    ) -> Option<HoverCard> {
        let ui = scale.ui;
        let setter = TextSetter {
            fonts,
            scale,
            info_style: CARD,
        };
        let text_width = |face, text: &str| fonts.width(face, text, scale);
        let padding = PADDING.1 * ui;
        let icon_column = 24.0 * ui;
        let max_width = (area_width as f32 - 2.0 * MARGIN * ui).max(1.0);
        let max_prose_width = MAX_DOC_WIDTH * ui;
        let mut content_width = problem.map_or(0.0, |(text, _)| {
            (text_width(Face::Body, text) + icon_column).min(max_prose_width)
        });
        let blocks = card_blocks(rows);
        let max_code_width = max_width - 2.0 * padding;
        // В блоке не меньше строки, поэтому следующие за этими в карточку уже не попадут.
        let shown_lines = MAX_LINES.min(area_height / scale.line(Face::Mono).max(1));
        for block in blocks.iter().take(shown_lines) {
            let block_width = match block {
                CardBlock::Code(_, row) => {
                    let lines = code_lines((fonts, scale), row.text, max_code_width);
                    let rights = lines
                        .iter()
                        .map(|line| line.left + text_width(Face::Mono, &line.text));

                    rights.fold(0.0, f32::max)
                }
                CardBlock::Doc(doc) => setter.doc_width(&setter.lay_doc(doc, max_prose_width)),
            };
            content_width = content_width.max(block_width);
        }
        let width =
            (content_width + 2.0 * padding).clamp((MIN_WIDTH * ui).min(max_width), max_width);
        let inner_width = width - 2.0 * padding;
        let prose_width = inner_width.min(max_prose_width);
        let mut parts: Vec<CardPart> = Vec::new();
        if let Some((text, _)) = problem {
            let label = diag_label(fonts, text, ((0.0, 0), prose_width - icon_column), scale);
            let row_count = label.height() / scale.size(DIAG_LINE_HEIGHT);
            parts.push(CardPart::Diag(text.to_owned(), row_count));
        }
        for block in &blocks {
            match (block, parts.last_mut()) {
                (CardBlock::Doc(doc), _) => {
                    // Колонки таблицы зависят от предела ширины, поэтому описание, которое вошло в
                    // карточку, остаётся таким, каким его мерили.
                    let widest_lines = setter.lay_doc(doc, max_prose_width);
                    let lines = match setter.doc_width(&widest_lines) <= prose_width + ROUNDING {
                        true => widest_lines,
                        false => setter.lay_doc(doc, prose_width + ROUNDING),
                    };
                    parts.push(CardPart::Doc(lines));
                }
                (CardBlock::Code(row_index, row), last_part) => {
                    // Строк больше предела карточка не покажет.
                    if matches!(&last_part, Some(CardPart::Code(code)) if code.len() >= MAX_LINES) {
                        continue;
                    }
                    let source = Arc::new(CodeSource {
                        row: *row_index,
                        text: row.text.to_owned(),
                        colors: row.colors.into(),
                    });
                    let lines = code_lines((fonts, scale), row.text, max_code_width);
                    let lines = lines.into_iter().map(|line| CodeRow {
                        line,
                        source: Arc::clone(&source),
                    });
                    match last_part {
                        Some(CardPart::Code(code)) => code.extend(lines),
                        _ => parts.push(CardPart::Code(lines.collect())),
                    }
                }
            }
        }
        // Пустые строки в конце описания не нужны, а всего в карточке не больше `MAX_LINES` строк.
        let mut remaining_lines = MAX_LINES;
        let mut remaining_height = area_height;
        for part in &mut parts {
            let (padding, line_height) = part.sizes(scale);
            let fitting_lines = remaining_height.saturating_sub(padding) / line_height.max(1);
            let max_lines = remaining_lines.min(fitting_lines);
            let lines = match part {
                CardPart::Diag(_, row_count) => {
                    *row_count = (*row_count).min(max_lines);
                    *row_count
                }
                CardPart::Doc(lines) => {
                    while lines.last().is_some_and(Vec::is_empty) {
                        lines.pop();
                    }
                    lines.truncate(max_lines);
                    lines.len()
                }
                CardPart::Code(code) => {
                    code.truncate(max_lines);
                    code.len()
                }
            };
            remaining_lines -= lines;
            if lines > 0 {
                remaining_height -= padding + lines * line_height;
            }
        }
        parts.retain(|part| match part {
            CardPart::Diag(_, row_count) => *row_count > 0,
            CardPart::Doc(lines) => !lines.is_empty(),
            CardPart::Code(code) => !code.is_empty(),
        });
        let card = HoverCard {
            parts,
            width,
            height: 0,
        };
        let height = (card.parts.iter()).map(|part| part.height(scale)).sum();

        (height > 0).then_some(HoverCard { height, ..card })
    }

    /// Место карточки под словом, левый нижний угол которого - `at` (от угла области `rect`). Если
    /// снизу не хватает места, карточка встаёт над словом.
    pub fn rect(&self, at: (f64, f64), rect: PixelRect, style: &UiStyle) -> Rect {
        let ui = style.scale.ui;
        let offset_and_margin = ((GAP_TO_WORD * ui) as i32, MARGIN * ui);

        anchor_by(
            style.line(),
            at,
            (self.width, self.height),
            rect,
            offset_and_margin,
        )
    }

    /// Рисует карточку на месте `rect`; `is_error` - замечание об ошибке, а не предупреждение,
    /// `underlined` - номер подчёркнутого слова (`words`).
    pub fn paint(
        &self,
        painter: &mut Painter,
        rect: Rect,
        is_error: bool,
        underlined: Option<usize>,
    ) {
        let (style, fonts) = (painter.style, painter.fonts);
        let (theme, scale) = (&style.theme, style.scale);
        let ui = scale.ui;
        let (padding_y, padding_x) = (PADDING.0 * ui, PADDING.1 * ui);
        let icon_column = 24.0 * ui;
        let (diag_line, code_line, doc_line) = (
            scale.size(DIAG_LINE_HEIGHT),
            scale.line(Face::Mono),
            scale.line(Face::Body),
        );
        painter.float(rect, FloatingShape::Popup);
        let Rect { left, top, .. } = rect;
        let mut next_top = top;
        let text_left = left + padding_x;
        let count = self.parts.len();
        for (part_index, part) in self.parts.iter().enumerate() {
            let part_top = next_top;
            let part_height = part.height(scale);
            match part {
                CardPart::Diag(text, row_count) => {
                    let (severity_icon, color) = match is_error {
                        false => (Icon::Warning, theme.warning),
                        true => (Icon::Error, theme.error),
                    };
                    let first_row = part_top + padding_y as i32;
                    let icon_top = scale.icon_top(Size::S16, first_row, diag_line);
                    painter
                        .out
                        .icon(severity_icon, Size::S16, (text_left, icon_top), color);
                    let text_width = rect.right() - padding_x - text_left - icon_column;
                    let place = ((text_left + icon_column, first_row), text_width);
                    let label = diag_label(fonts, text, place, scale);
                    let frame = Rect {
                        left: place.0.0,
                        top: first_row,
                        width: text_width,
                        height: row_count * diag_line,
                    };
                    let label = match label.height() > frame.height {
                        true => diag_rows(fonts, text, frame, scale),
                        false => label,
                    };
                    painter.out.text(&label, theme.text);
                    // Черта отделяет замечание от кода и описания под ним.
                    if part_index + 1 < count {
                        let border = scale.size(1.0);
                        let border_top = part_top + (part_height - border) as i32;
                        let border_color = painter.raised_hair();
                        painter
                            .out
                            .fill((left, rect.right()), border_top, border, border_color);
                    }
                }
                CardPart::Code(code) => {
                    // Подложка кода идёт во всю ширину карточки, а у её верхнего и нижнего края
                    // скруглена вместе с ней.
                    let radius = FloatingShape::Popup.radius() * ui;
                    let edges = (left, rect.right());
                    painter
                        .out
                        .round(edges, (part_top, part_height), radius, theme.inset);
                    let corner_height = (radius.ceil() as usize).min(part_height / 2);
                    if part_index > 0 {
                        painter
                            .out
                            .fill(edges, part_top, corner_height, theme.inset);
                    }
                    if part_index + 1 < count {
                        let bottom = part_top + (part_height - corner_height) as i32;
                        painter.out.fill(edges, bottom, corner_height, theme.inset);
                    }
                    for (index, CodeRow { line, source }) in code.iter().enumerate() {
                        let frame = Rect {
                            left: text_left + line.left,
                            top: part_top + padding_y as i32 + (index * code_line) as i32,
                            width: rect.right() - padding_x - text_left - line.left + ROUNDING,
                            height: code_line,
                        };
                        let label = fonts.label(Face::Mono, &line.text, frame, Fit::CutEnd, scale);
                        let tint = LineColors {
                            spans: Arc::clone(&source.colors),
                            base: line.start,
                        };
                        painter.out.code(&label, theme.text, Some(tint));
                    }
                }
                CardPart::Doc(lines) => {
                    let colors = InfoColors {
                        plain: theme.muted,
                        strong: theme.text,
                        fill: blend(theme.raised, theme.text, FILL_ACTIVE),
                    };
                    for (index, runs) in lines.iter().enumerate() {
                        let row_top = part_top + padding_y as i32 + (index * doc_line) as i32;
                        for run in runs {
                            // Ссылка на место в коде - имя: без наведения оно выглядит текстом.
                            let plain_run = run.file_link().map(|_| TextRun {
                                style: RunStyle::Plain,
                                ..run.clone()
                            });
                            let run = plain_run.as_ref().unwrap_or(run);
                            super::docblock::paint_run(
                                painter.out,
                                (style, fonts),
                                run,
                                ((text_left, rect.right() - padding_x), row_top, doc_line),
                                (CARD, colors),
                            );
                        }
                    }
                }
            }
            next_top += part_height as i32;
        }
        if let Some(word) = underlined {
            self.underline(word, painter, rect);
        }
    }
}

/// Замечание `text` в рамке `frame`: лишние строки заменяет многоточие.
fn diag_rows(fonts: &Fonts, text: &str, frame: Rect, scale: Scale) -> Label {
    let runs = [(Face::Body, text)];
    let paragraph = Paragraph::new(&runs).with_row_height(scale.size(DIAG_LINE_HEIGHT));

    fonts.paragraph(paragraph, frame, Fit::Wrap, scale)
}

/// Замечание `text` целиком: перенесено по ширине `width` от угла `corner`.
fn diag_label(
    fonts: &Fonts,
    text: &str,
    ((left, top), width): ((f32, i32), f32),
    scale: Scale,
) -> Label {
    let frame = Rect {
        left,
        top,
        width,
        height: usize::MAX,
    };

    diag_rows(fonts, text, frame, scale).in_own_height()
}

/// Строка подсказки. Текст описания - в разметке Markdown.
pub struct InfoRow<'a> {
    pub text: &'a str,
    pub colors: &'a [Span],
    pub code: bool,
}

/// Размеры карточки при масштабе 1 (`pc-hovercard`): наибольшая ширина описания, наименьшая ширина
/// карточки, поля, высота строки замечания, отступ от слова, поле до краёв редактора.
pub(crate) const MAX_DOC_WIDTH: f32 = 580.0;
pub(crate) const MIN_WIDTH: f32 = 280.0;
pub(crate) const PADDING: (f32, f32) = (8.0, 12.0);
pub(crate) const DIAG_LINE_HEIGHT: f32 = 20.0;
pub(crate) const GAP_TO_WORD: f32 = 4.0;
pub(crate) const MARGIN: f32 = 8.0;
/// Запас на округление ширины описания, по которому посчитана ширина карточки.
const ROUNDING: f32 = 0.1;
/// Отступ продолжения перенесённой строки кода, в пробелах.
const CONTINUATION_INDENT: usize = 4;
/// Отступ пункта списка на уровень вложенности.
const ITEM_INDENT: f32 = 16.0;
/// Сколько строк подсказка показывает самое большее.
pub(crate) const MAX_LINES: usize = 24;

/// Вид куска описания.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RunStyle {
    Plain,
    Strong,
    Italic,
    Code,
    /// Строка блока кода: моноширинная, без подложки под каждым куском.
    Block,
    /// Ссылка с адресом.
    Link(String),
}

/// Начертания и отступы описания при масштабе 1.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InfoStyle {
    pub(crate) body: Face,
    pub(crate) strong: Face,
    pub(crate) code: Face,
    /// Отступ пункта списка на уровень вложенности: `bullet` - с маркером, `number` - с номером.
    pub(crate) bullet: f32,
    pub(crate) number: f32,
    /// Поля подложки кода внутри строки, слева и справа.
    pub(crate) pad: f32,
    /// Поля блока кода, слева и справа.
    pub(crate) block: f32,
    /// Зазор между первой ячейкой строки таблицы и остальными.
    pub(crate) cell: f32,
}

impl InfoStyle {
    pub(crate) fn face(&self, style: &RunStyle) -> Face {
        match style {
            RunStyle::Strong => self.strong,
            RunStyle::Code | RunStyle::Block => self.code,
            _ => self.body,
        }
    }
}

/// Начертания и отступы описания в карточке.
pub(crate) const CARD: InfoStyle = InfoStyle {
    body: Face::Body,
    strong: Face::Strong,
    code: Face::Mono,
    bullet: ITEM_INDENT,
    number: ITEM_INDENT,
    pad: CODE_PAD,
    block: 0.0,
    cell: 8.0,
};

/// Поля подложки кода внутри строки описания, слева и справа.
const CODE_PAD: f32 = 3.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn card(row: InfoRow, area_width: usize) -> HoverCard {
        HoverCard::lay(
            &[row],
            None,
            (area_width, 1000),
            (Scale::DEFAULT, &Fonts::new()),
        )
        .unwrap()
    }

    #[test]
    fn address_of_a_link_does_not_widen_the_card() {
        let doc = |text| InfoRow {
            text,
            colors: &[],
            code: false,
        };
        let long_link = format!("[имя](https://example.org/{})", "a".repeat(200));
        assert_eq!(card(doc(&long_link), 900).width, MIN_WIDTH);
        let words = "слово ".repeat(12);
        let width = card(doc(&words), 900).width;
        let text_width = Fonts::new().width(Face::Body, words.trim_end(), Scale::DEFAULT);
        assert!(
            (width - text_width - 2.0 * PADDING.1).abs() < 1.0,
            "{width}"
        );
    }

    /// Карточка сжимается по таблице, и первая колонка от этого не переносится.
    #[test]
    fn first_column_of_a_table_is_not_wrapped_by_its_own_card() {
        let label = "длинное название параметра";
        let table = format!("| имя | тип |\n|---|---|\n| {label} | int |\n");
        let row = InfoRow {
            text: &table,
            colors: &[],
            code: false,
        };
        let card = card(row, 900);
        let [CardPart::Doc(lines)] = &card.parts[..] else {
            panic!("одно описание");
        };
        let texts = lines.iter().map(|line| line.iter().map(|run| &*run.text));
        let texts: Vec<String> = texts.map(Iterator::collect).collect();
        assert!(texts.iter().any(|text| text.contains(label)), "{texts:?}");
    }

    /// Длинная строка кода, которой в карточке уже не видно, шире её не делает.
    #[test]
    fn hidden_code_does_not_widen_the_card() {
        let long_line = "x".repeat(100);
        let fonts = Fonts::new();
        let width_of = |place: usize| {
            let code = (0..=MAX_LINES).map(|index| InfoRow {
                text: if index == place { &long_line } else { "a" },
                colors: &[],
                code: true,
            });
            let look = (Scale::DEFAULT, &fonts);

            HoverCard::lay(&code.collect::<Vec<_>>(), None, (2000, 1000), look)
                .unwrap()
                .width
        };
        assert_eq!(width_of(MAX_LINES), MIN_WIDTH);
        assert!(width_of(MAX_LINES - 1) > MIN_WIDTH);
    }

    /// Ширина таблицы считается по всем её строкам сразу: вторые ячейки стоят правее самой широкой
    /// первой.
    #[test]
    fn card_is_as_wide_as_its_table() {
        let fonts = Fonts::new();
        let last_cell = "значение в правой колонке таблицы";
        let table = [
            "| имя | описание |".to_owned(),
            "| --- | --- |".to_owned(),
            "| очень длинное имя строки | да |".to_owned(),
            format!("| имя | {last_cell} |"),
        ];
        let rows = table.each_ref().map(|text| InfoRow {
            text,
            colors: &[],
            code: false,
        });
        let card = HoverCard::lay(&rows, None, (900, 1000), (Scale::DEFAULT, &fonts)).unwrap();
        let CardPart::Doc(lines) = &card.parts[0] else {
            panic!("описание");
        };
        assert_eq!(lines.len(), 3, "строки таблицы не перенесены");
        let first_right = (lines.iter())
            .map(|line| {
                line[0].x + fonts.width(line[0].face, line[0].text.trim_end(), Scale::DEFAULT)
            })
            .fold(0.0, f32::max);
        for line in lines {
            let second_left = line.iter().find(|run| run.x > line[0].x).unwrap().x;
            assert!(second_left > first_right, "{second_left} {first_right}");
        }
    }

    /// Длинное замечание и описание переносятся по ширине прозы, даже если код шире неё.
    #[test]
    fn prose_is_not_wider_than_its_limit() {
        let fonts = Fonts::new();
        let words = "слово ".repeat(100);
        let lay = |rows: &[InfoRow]| {
            HoverCard::lay(
                rows,
                Some((&words, true)),
                (2000, 1000),
                (Scale::DEFAULT, &fonts),
            )
            .unwrap()
        };
        let card = lay(&[]);
        assert!(
            card.width <= MAX_DOC_WIDTH + 2.0 * PADDING.1,
            "{}",
            card.width
        );
        let code = InfoRow {
            text: &"x".repeat(120),
            colors: &[],
            code: true,
        };
        let doc = InfoRow {
            text: &words,
            colors: &[],
            code: false,
        };
        let card = lay(&[code, doc]);
        assert!(card.width > MAX_DOC_WIDTH + 2.0 * PADDING.1);
        // Замечание переносится по той же ширине, что и в карточке без кода.
        let problem_rows = |card: &HoverCard| {
            card.parts.iter().find_map(|part| match part {
                CardPart::Diag(_, row_count) => Some(*row_count),
                _ => None,
            })
        };
        assert!(problem_rows(&card) > Some(1));
        assert_eq!(problem_rows(&card), problem_rows(&lay(&[])));
        assert!(
            card.parts
                .iter()
                .any(|part| matches!(part, CardPart::Doc(_)))
        );
        for part in &card.parts {
            let width = match part {
                CardPart::Diag(..) => continue,
                CardPart::Doc(lines) => (lines.iter().flatten())
                    .map(|run| run.x + fonts.width(run.face, run.text.trim_end(), Scale::DEFAULT))
                    .fold(0.0, f32::max),
                CardPart::Code(_) => continue,
            };
            assert!(width <= MAX_DOC_WIDTH + 1.0, "{width}");
        }
    }

    /// Строки, которые помещаются в карточку по ширине, показаны целиком и в очень узкой панели.
    #[test]
    fn code_fits_the_narrowest_card() {
        let text = "    fn name(argument: Type) -> Result<(), Error>";
        for area_width in [60, 90, 120, 200, 600] {
            let row = InfoRow {
                text,
                colors: &[],
                code: true,
            };
            let card = card(row, area_width);
            let CardPart::Code(lines) = &card.parts[0] else {
                panic!("код");
            };
            let fonts = Fonts::new();
            for CodeRow { line, .. } in lines {
                let width = line.left + fonts.width(Face::Mono, &line.text, Scale::DEFAULT);
                let inner_width = card.width - 2.0 * PADDING.1;
                assert!(width <= inner_width + 0.1, "{area_width}: {:?}", line.text);
            }
            let letters = |text: &str| text.replace(' ', "");
            let shown_text: String = lines.iter().map(|row| letters(&row.line.text)).collect();
            assert!(letters(text).starts_with(&shown_text));
            assert!(shown_text == letters(text) || lines.len() == MAX_LINES);
        }
    }
}
