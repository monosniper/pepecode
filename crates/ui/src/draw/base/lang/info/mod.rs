//! Подсказка о слове под указателем: ошибка в этом месте, код с подсветкой и описание по
//! разметке Markdown.

use crate::draw::base::{
    Face, Painter, Rect, draw_slanted, draw_tinted,
    kit::{Canvas, Elevation, Icon, Layer, Role, Size, Target},
    size,
};
use crate::{
    syntax::Span,
    theme::{ITALIC, ROMAN},
};

mod flow;

pub(crate) use flow::{CodeLine, InfoColors, Piece, Setter};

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
pub(crate) const AWAY: f32 = 4.0;
pub(crate) const MARGIN: f32 = 8.0;
/// Отступ продолжения перенесённой строки кода, в пробелах.
const HANG: usize = 4;
/// Отступ пункта списка на уровень вложенности.
const ITEM: f32 = 16.0;
/// Больше стольких строк подсказка не показывает.
pub(crate) const LINES: usize = 24;

/// Вид куска описания.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Look {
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
    /// Отступ пункта списка со знаком и с номером на уровень вложенности.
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
    pub(crate) fn face(&self, look: &Look) -> Face {
        match look {
            Look::Strong => self.strong,
            Look::Code | Look::Block => self.code,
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

/// Часть подсказки: замечание (перенесённые строки), код или описание (строки из кусков).
enum Part {
    Diag(Vec<String>),
    Code(Vec<CodeLine>),
    Doc(Vec<Vec<Piece>>),
}

/// Подложка кода внутри строки описания: поля слева и справа.
const CODE_PAD: f32 = 3.0;

impl Painter {
    /// Рисует подсказку под словом, левый нижний угол которого - `at`, а если снизу не хватает
    /// места - над ним: замечание `error` (текст и ошибка ли это), код на утопленной подложке
    /// во всю ширину карточки, описание. Карточка не шире области без полей: длинный код
    /// переносится, а не обрезается. Ссылки описания - в ссылках кадра для щелчка.
    pub fn info(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        at: (f64, f64),
        rows: &[InfoRow],
        error: Option<(&str, bool)>,
    ) {
        let canvas = &mut canvas.above(Layer::Over);
        let theme = self.theme;
        let (pad_y, pad_x) = (PAD.0 * scale, PAD.1 * scale);
        let icon = 24.0 * scale;
        let most = (canvas.area.width as f32 - 2.0 * MARGIN * scale).max(1.0);
        // Описание и замечание - до 580, код - по самой длинной строке до края области.
        let mut widest = error.map_or(0.0, |(text, _)| {
            self.measure(Face::Body, text, scale) + icon
        });
        for row in rows {
            let width = match row.code {
                true => self.measure(Face::Mono, row.text, scale),
                false => self.measure(Face::Body, row.text, scale).min(WIDTH * scale),
            };
            widest = widest.max(width);
        }
        let width = (widest + 2.0 * pad_x).clamp((NARROW * scale).min(most), most);
        let room = width - 2.0 * pad_x;
        let mut parts: Vec<Part> = Vec::new();
        if let Some((text, _)) = error {
            parts.push(Part::Diag(self.wrap_measured(
                Face::Body,
                text,
                room - icon,
                scale,
            )));
        }
        let mut doc = String::new();
        let flush = |painter: &mut Painter, doc: &mut String, parts: &mut Vec<Part>| {
            if !doc.trim().is_empty() {
                let lines = painter.lay_doc(doc, room, scale);
                parts.push(Part::Doc(lines));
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
                    let lines = self.wrap_code(row, room, scale);
                    match (doc.trim().is_empty(), last) {
                        (true, Some(Part::Code(code))) => code.extend(lines),
                        _ => {
                            flush(self, &mut doc, &mut parts);
                            parts.push(Part::Code(lines));
                        }
                    }
                }
            }
        }
        flush(self, &mut doc, &mut parts);
        // Пустые строки в конце описания не нужны; всё вместе - не больше `LINES` строк.
        let mut left_lines = LINES;
        for part in &mut parts {
            let lines = match part {
                Part::Diag(lines) => {
                    lines.truncate(left_lines);
                    lines.len()
                }
                Part::Doc(lines) => {
                    while lines.last().is_some_and(Vec::is_empty) {
                        lines.pop();
                    }
                    lines.truncate(left_lines);
                    lines.len()
                }
                Part::Code(code) => {
                    code.truncate(left_lines);
                    code.len()
                }
            };
            left_lines -= lines;
        }
        parts.retain(|part| match part {
            Part::Diag(lines) => !lines.is_empty(),
            Part::Doc(lines) => !lines.is_empty(),
            Part::Code(code) => !code.is_empty(),
        });
        let (diag, mono, body) = (
            size(DIAG_LINE, scale),
            Face::Mono.line(scale),
            Face::Body.line(scale),
        );
        let tall = |part: &Part| -> usize {
            let pad = 2 * pad_y as usize;
            match part {
                Part::Diag(lines) => pad + lines.len() * diag + size(1.0, scale),
                Part::Code(code) => pad + code.len() * mono,
                Part::Doc(lines) => pad + lines.len() * body + size(4.0, scale),
            }
        };
        let height = parts.iter().map(tall).sum::<usize>();
        if height == 0 {
            return;
        }
        let away = ((AWAY * scale) as i32, MARGIN * scale);
        let rect = crate::draw::base::kit::anchor(scale, at, (width, height), canvas.area, away);
        let Rect { left, top, .. } = rect;
        self.float(canvas, scale, rect, Elevation::Low);
        self.hit(canvas, rect, Target::Info, Role::Area);
        let mut y = top;
        let x = left + pad_x;
        let count = parts.len();
        for (place, part) in parts.iter().enumerate() {
            let part_top = y;
            let part_height = tall(part);
            match part {
                Part::Diag(lines) => {
                    let (sign, color) = match error {
                        Some((_, false)) => (Icon::Warning, theme.warning),
                        _ => (Icon::Error, theme.error),
                    };
                    let row_top = part_top + pad_y as i32;
                    let sign_top = Size::S16.top(row_top, diag, scale);
                    self.icons
                        .draw(canvas, scale, sign, Size::S16, (x, sign_top), color);
                    for (index, text) in lines.iter().enumerate() {
                        let row = row_top + (index * diag) as i32;
                        let top = Face::Body.centered(row, diag, scale);
                        self.write(canvas, scale, Face::Body, text, (x + icon, top), theme.text);
                    }
                    // Черта под замечанием отделяет его от кода и описания ниже.
                    if place + 1 < count {
                        let ring = size(1.0, scale);
                        let rule = part_top + (part_height - ring) as i32;
                        canvas.fill(left, rect.right(), rule, ring, self.raised_hair());
                    }
                }
                Part::Code(code) => {
                    // Код - во всю ширину карточки (`pc-hovercard-code`), у края карточки
                    // скруглён по ней.
                    let radius = Elevation::Low.radius() * scale;
                    let edges = (left, rect.right());
                    canvas.round(edges, part_top, part_height, radius, theme.inset);
                    let corner = (radius.ceil() as usize).min(part_height / 2);
                    if place > 0 {
                        canvas.fill(edges.0, edges.1, part_top, corner, theme.inset);
                    }
                    if place + 1 < count {
                        let bottom = part_top + (part_height - corner) as i32;
                        canvas.fill(edges.0, edges.1, bottom, corner, theme.inset);
                    }
                    let mut clip =
                        canvas.part(0, 0, (rect.right() - pad_x).max(0.0) as usize, usize::MAX);
                    for (index, row) in code.iter().enumerate() {
                        let top = part_top + pad_y as i32 + (index * mono) as i32;
                        let tint = Some((row.colors.as_slice(), 0, &theme));
                        let laid = crate::draw::base::kit::label(
                            &mut self.labels,
                            &mut self.fonts,
                            Face::Mono,
                            &row.text,
                            scale,
                        );
                        let (fonts, glyphs) = (&mut self.fonts, &mut self.glyphs);
                        draw_tinted(&mut clip, fonts, glyphs, laid, (x, top), theme.text, tint);
                    }
                }
                Part::Doc(lines) => {
                    let ink = InfoColors {
                        plain: theme.muted,
                        strong: theme.text,
                        fill: self.on_raised(crate::draw::base::FILL_ACTIVE),
                    };
                    for (index, pieces) in lines.iter().enumerate() {
                        let row = part_top + pad_y as i32 + (index * body) as i32;
                        for piece in pieces {
                            self.doc_piece(canvas, scale, piece, (x, row, body), (CARD, ink), None);
                        }
                    }
                }
            }
            y += part_height as i32;
        }
    }

    /// Рисует кусок описания `piece` в строке с левым краем, верхом и высотой `at` начертаниями
    /// `prose` цветами `ink`. Ссылка встаёт в ссылки кадра с первой строкой докблока `doc`
    /// (у описания подсказки его нет) и оставляет место в карте кадра для щелчка.
    pub(crate) fn doc_piece(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        piece: &Piece,
        at: (f32, i32, usize),
        (prose, ink): (InfoStyle, InfoColors),
        doc: Option<usize>,
    ) {
        let theme = self.theme;
        let (left, row, line) = at;
        let face = piece.face;
        let text = piece.text.trim_end();
        let mut x = left + piece.x;
        let top = face.centered(row, line, scale);
        let laid =
            crate::draw::base::kit::label(&mut self.labels, &mut self.fonts, face, text, scale);
        let width = laid.width;
        let (color, slant) = match &piece.look {
            Look::Plain => (ink.plain, ROMAN),
            Look::Strong => (ink.strong, ROMAN),
            Look::Italic => (ink.plain, ITALIC),
            Look::Code | Look::Block => (theme.text, ROMAN),
            Look::Link(_) => (theme.info, ROMAN),
        };
        if piece.look == Look::Code {
            let pad = prose.pad * scale;
            let high = row + size(1.0, scale) as i32;
            let tall = line.saturating_sub(2 * size(1.0, scale));
            canvas.round(
                (x, x + width + 2.0 * pad),
                high,
                tall,
                3.0 * scale,
                ink.fill,
            );
            x += pad;
        }
        let laid =
            crate::draw::base::kit::label(&mut self.labels, &mut self.fonts, face, text, scale);
        draw_slanted(
            canvas,
            (&mut self.fonts, &mut self.glyphs),
            laid,
            (x, top),
            (color, slant),
        );
        if let Look::Link(url) = &piece.look {
            let target = Target::Link(self.links.len());
            let hovered = self.hover == target;
            let under = row + line as i32 - size(2.0, scale) as i32;
            let thick = size(1.0, scale);
            let underline = if hovered { theme.text } else { theme.info };
            canvas.fill(x, x + width, under, thick, underline);
            let rect = Rect {
                left: x,
                top: row,
                width,
                height: line,
            };
            self.hit(canvas, rect, target, Role::Link);
            self.links.push(Link {
                url: url.clone(),
                doc,
            });
        }
    }

    /// Ссылка прошлого кадра с номером `index` (`Target::Link`).
    pub fn link(&self, index: usize) -> Option<&Link> {
        self.links.get(index)
    }
}

/// Нажимаемая ссылка кадра: адрес или имя кода и первая строка оформленного докблока, в
/// котором она стоит (у ссылки описания подсказки о слове её нет).
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub url: String,
    pub doc: Option<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_reaches_the_card_edges_without_a_frame() {
        let mut painter = Painter::new();
        let (width, height) = (700, 200);
        let mut pixels = vec![0; width * height];
        let mut canvas = crate::draw::base::tests::whole(&mut pixels, width);
        let rows = [InfoRow {
            text: "protected const int TIMEOUT = 15;",
            colors: &[],
            code: true,
        }];
        painter.info(&mut canvas, 1.0, (40.0, 30.0), &rows, None);
        // Карточка с верхом 34: код 8 + 18 + 8 во всю её высоту, без полос `raised`.
        let inset = painter.theme.inset;
        let at = |x: usize, y: usize| pixels[y * width + x];
        assert_eq!(at(100, 34), inset);
        assert_eq!(at(100, 34 + 33), inset);
        assert_eq!(at(41 + 10, 34 + 17), inset);
        assert_ne!(at(100, 34 + 34), inset);
    }
}
