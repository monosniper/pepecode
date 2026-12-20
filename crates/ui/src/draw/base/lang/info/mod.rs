//! Подсказка о слове под указателем: ошибка в этом месте, код с подсветкой и описание по
//! разметке Markdown.

use crate::draw::base::{
    Face, Painter, Rect, draw_slanted,
    kit::{Canvas, Role, Target},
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

/// Подложка кода внутри строки описания: поля слева и справа.
const CODE_PAD: f32 = 3.0;

impl Painter {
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
}

/// Нажимаемая ссылка кадра: адрес или имя кода и первая строка оформленного докблока, в
/// котором она стоит (у ссылки описания подсказки о слове её нет).
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub url: String,
    pub doc: Option<usize>,
}
