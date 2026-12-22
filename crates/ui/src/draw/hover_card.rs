//! Карточка подсказки о слове под указателем: замечание, код на утопленной подложке во всю
//! ширину карточки, описание по разметке Markdown.

pub(crate) mod text_layout;

use super::{Face, Fonts, Icon, LineColors, Rect, Scale, Size, UiStyle, parts::Painter};
use crate::{
    draw::{
        FILL_ACTIVE, FloatingShape, PixelRect,
        canvas::blend,
        hover_card::text_layout::{CodeLine, InfoColors, TextRun, TextSetter},
        overlays::anchor_by,
    },
    syntax::Span,
};

/// Часть карточки: замечание (перенесённые строки), код или описание (строки из кусков).
enum CardPart {
    Diag(Vec<String>),
    Code(Vec<CodeLine>),
    Doc(Vec<Vec<TextRun>>),
}

/// Разложенная карточка: части, ширина и высота.
pub struct HoverCard {
    parts: Vec<CardPart>,
    pub width: f32,
    pub height: usize,
}

impl HoverCard {
    /// Карточка строк `rows` и замечания `error` (текст и ошибка ли это) в области шириной
    /// `room`: описание и замечание - до 580, код - по самой длинной строке до края области.
    /// Пустая - `None`.
    pub fn lay(
        rows: &[InfoRow],
        error: Option<(&str, bool)>,
        room: usize,
        (scale, fonts): (Scale, &Fonts),
    ) -> Option<HoverCard> {
        let ui = scale.ui;
        let mut width = |face, text: &str, _| fonts.width(face, text, scale);
        let mut setter = TextSetter(&mut width);
        let measure = |face, text: &str| fonts.width(face, text, scale);
        let pad_x = PAD.1 * ui;
        let icon = 24.0 * ui;
        let most = (room as f32 - 2.0 * MARGIN * ui).max(1.0);
        let mut widest = error.map_or(0.0, |(text, _)| measure(Face::Body, text) + icon);
        for row in rows {
            let width = match row.code {
                true => measure(Face::Mono, row.text),
                false => measure(Face::Body, row.text).min(WIDTH * ui),
            };
            widest = widest.max(width);
        }
        let width = (widest + 2.0 * pad_x).clamp((NARROW * ui).min(most), most);
        let room = width - 2.0 * pad_x;
        let mut parts: Vec<CardPart> = Vec::new();
        if let Some((text, _)) = error {
            let lines = setter.wrap_measured(Face::Body, text, room - icon, ui);
            parts.push(CardPart::Diag(lines));
        }
        let mut doc = String::new();
        let flush = |setter: &mut TextSetter, doc: &mut String, parts: &mut Vec<CardPart>| {
            if !doc.trim().is_empty() {
                parts.push(CardPart::Doc(setter.lay_doc(doc, room, ui)));
            }
            doc.clear();
        };
        for row in rows {
            match (row.code, parts.last_mut()) {
                (false, _) => {
                    doc.push_str(row.text);
                    doc.push('\n');
                }
                (true, last) => {
                    let lines = setter.wrap_code(row, room, ui);
                    match (doc.trim().is_empty(), last) {
                        (true, Some(CardPart::Code(code))) => code.extend(lines),
                        _ => {
                            flush(&mut setter, &mut doc, &mut parts);
                            parts.push(CardPart::Code(lines));
                        }
                    }
                }
            }
        }
        flush(&mut setter, &mut doc, &mut parts);
        // Пустые строки в конце описания не нужны; всё вместе - не больше `LINES` строк.
        let mut left_lines = LINES;
        for part in &mut parts {
            let lines = match part {
                CardPart::Diag(lines) => {
                    lines.truncate(left_lines);
                    lines.len()
                }
                CardPart::Doc(lines) => {
                    while lines.last().is_some_and(Vec::is_empty) {
                        lines.pop();
                    }
                    lines.truncate(left_lines);
                    lines.len()
                }
                CardPart::Code(code) => {
                    code.truncate(left_lines);
                    code.len()
                }
            };
            left_lines -= lines;
        }
        parts.retain(|part| match part {
            CardPart::Diag(lines) => !lines.is_empty(),
            CardPart::Doc(lines) => !lines.is_empty(),
            CardPart::Code(code) => !code.is_empty(),
        });
        let card = HoverCard {
            parts,
            width,
            height: 0,
        };
        let height = (card.parts.iter()).map(|part| card.tall(part, scale)).sum();

        (height > 0).then_some(HoverCard { height, ..card })
    }

    /// Высота части.
    fn tall(&self, part: &CardPart, scale: Scale) -> usize {
        let pad = 2 * (PAD.0 * scale.ui) as usize;
        match part {
            CardPart::Diag(lines) => pad + lines.len() * scale.size(DIAG_LINE) + scale.size(1.0),
            CardPart::Code(code) => pad + code.len() * scale.line(Face::Mono),
            CardPart::Doc(lines) => pad + lines.len() * scale.line(Face::Body) + scale.size(4.0),
        }
    }

    /// Место под словом, левый нижний угол которого - `at` (от угла области `rect`), а если снизу
    /// не хватает места - над ним.
    pub fn rect(&self, at: (f64, f64), rect: PixelRect, style: &UiStyle) -> Rect {
        let ui = style.scale.ui;
        let away = ((GAP_TO_WORD * ui) as i32, MARGIN * ui);

        anchor_by(style.line(), at, (self.width, self.height), rect, away)
    }

    /// Ссылки описания на месте `rect`: прямоугольник текста ссылки и адрес.
    pub fn links(&self, rect: Rect, style: &UiStyle, fonts: &Fonts) -> Vec<(Rect, String)> {
        let scale = style.scale;
        let (pad_y, pad_x) = (PAD.0 * scale.ui, PAD.1 * scale.ui);
        let body = scale.line(Face::Body);
        let mut top = rect.top;
        let mut found = Vec::new();
        for part in &self.parts {
            if let CardPart::Doc(lines) = part {
                for (index, pieces) in lines.iter().enumerate() {
                    let row = top + pad_y as i32 + (index * body) as i32;
                    for piece in pieces {
                        let RunStyle::Link(url) = &piece.style else {
                            continue;
                        };
                        let width = fonts.width(piece.face, piece.text.trim_end(), scale);
                        let left = rect.left + pad_x + piece.x;
                        let spot = Rect {
                            left,
                            top: row,
                            width,
                            height: body,
                        };
                        found.push((spot, url.clone()));
                    }
                }
            }
            top += self.tall(part, scale) as i32;
        }

        found
    }

    /// Рисует карточку на месте `rect`; `error` - ошибка ли замечание.
    pub fn paint(&self, painter: &mut Painter, rect: Rect, error: bool) {
        let (style, fonts) = (painter.style, painter.fonts);
        let (theme, scale) = (&style.theme, style.scale);
        let ui = scale.ui;
        let (pad_y, pad_x) = (PAD.0 * ui, PAD.1 * ui);
        let icon = 24.0 * ui;
        let (diag, mono, body) = (
            scale.size(DIAG_LINE),
            scale.line(Face::Mono),
            scale.line(Face::Body),
        );
        painter.float(rect, FloatingShape::Popup);
        let Rect { left, top, .. } = rect;
        let mut y = top;
        let x = left + pad_x;
        let count = self.parts.len();
        for (place, part) in self.parts.iter().enumerate() {
            let part_top = y;
            let part_height = self.tall(part, scale);
            match part {
                CardPart::Diag(lines) => {
                    let (severity_icon, color) = match error {
                        false => (Icon::Warning, theme.warning),
                        true => (Icon::Error, theme.error),
                    };
                    let row_top = part_top + pad_y as i32;
                    let icon_top = scale.icon_top(Size::S16, row_top, diag);
                    painter
                        .out
                        .icon(severity_icon, Size::S16, (x, icon_top), color);
                    for (index, text) in lines.iter().enumerate() {
                        let row = row_top + (index * diag) as i32;
                        let top = scale.centered(Face::Body, row, diag);
                        painter.write(Face::Body, text, (x + icon, top), theme.text);
                    }
                    // Черта под замечанием отделяет его от кода и описания ниже.
                    if place + 1 < count {
                        let ring = scale.size(1.0);
                        let rule = part_top + (part_height - ring) as i32;
                        let hair = painter.raised_hair();
                        painter.out.fill((left, rect.right()), rule, ring, hair);
                    }
                }
                CardPart::Code(code) => {
                    // Код - во всю ширину карточки, у края карточки скруглён по ней.
                    let radius = FloatingShape::Popup.radius() * ui;
                    let edges = (left, rect.right());
                    painter
                        .out
                        .round(edges, (part_top, part_height), radius, theme.inset);
                    let corner = (radius.ceil() as usize).min(part_height / 2);
                    if place > 0 {
                        painter.out.fill(edges, part_top, corner, theme.inset);
                    }
                    if place + 1 < count {
                        let bottom = part_top + (part_height - corner) as i32;
                        painter.out.fill(edges, bottom, corner, theme.inset);
                    }
                    let clip = PixelRect {
                        left: 0,
                        top: 0,
                        width: (rect.right() - pad_x).max(0.0) as usize,
                        height: usize::MAX,
                    };
                    painter.out.part(clip, |out| {
                        for (index, row) in code.iter().enumerate() {
                            let top = part_top + pad_y as i32 + (index * mono) as i32;
                            let line = fonts.lay(Face::Mono, &row.text, scale);
                            let tint = LineColors {
                                spans: row.colors.as_slice().into(),
                                base: 0,
                            };
                            out.code(&line, (x, top), theme.text, Some(tint));
                        }
                    });
                }
                CardPart::Doc(lines) => {
                    let ink = InfoColors {
                        plain: theme.muted,
                        strong: theme.text,
                        fill: blend(theme.raised, theme.text, FILL_ACTIVE),
                    };
                    for (index, pieces) in lines.iter().enumerate() {
                        let row = part_top + pad_y as i32 + (index * body) as i32;
                        for it in pieces {
                            super::docblock::piece(
                                painter.out,
                                (style, fonts),
                                it,
                                (x, row, body),
                                (CARD, ink),
                            );
                        }
                    }
                }
            }
            y += part_height as i32;
        }
    }
}

/// Строка подсказки: текст, цвета подсветки и код ли это. Текст описания - разметка Markdown.
pub struct InfoRow<'a> {
    pub text: &'a str,
    pub colors: &'a [Span],
    pub code: bool,
}

/// Подсказка при масштабе 1 (`pc-hovercard`): наибольшая ширина описания, наименьшая ширина,
/// поля, высота строки замечания, отступ от слова, поле до краёв редактора.
pub(crate) const WIDTH: f32 = 580.0;
pub(crate) const NARROW: f32 = 280.0;
pub(crate) const PAD: (f32, f32) = (8.0, 12.0);
pub(crate) const DIAG_LINE: f32 = 20.0;
pub(crate) const GAP_TO_WORD: f32 = 4.0;
pub(crate) const MARGIN: f32 = 8.0;
/// Отступ продолжения перенесённой строки кода, в пробелах.
const CONTINUATION_INDENT: usize = 4;
/// Отступ пункта списка на уровень вложенности.
const ITEM: f32 = 16.0;
/// Больше стольких строк подсказка не показывает.
pub(crate) const LINES: usize = 24;

/// Вид куска описания.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RunStyle {
    Plain,
    Strong,
    Italic,
    Code,
    /// Строка блока кода: моноширинно, без подложки куска.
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
    /// Отступ пункта списка с маркером и с номером на уровень вложенности.
    pub(crate) bullet: f32,
    pub(crate) number: f32,
    /// Поле подложки кода в строке слева и справа.
    pub(crate) pad: f32,
    /// Поле блока кода слева и справа.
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

/// Описание подсказки.
pub(crate) const CARD: InfoStyle = InfoStyle {
    body: Face::Body,
    strong: Face::Strong,
    code: Face::Mono,
    bullet: ITEM,
    number: ITEM,
    pad: CODE_PAD,
    block: 0.0,
    cell: 8.0,
};

/// Подложка кода внутри строки описания: поля слева и справа.
const CODE_PAD: f32 = 3.0;
