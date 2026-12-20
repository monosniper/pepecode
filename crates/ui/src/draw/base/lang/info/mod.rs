//! Подсказка о слове под указателем: ошибка в этом месте, код с подсветкой и описание по
//! разметке Markdown.

use crate::draw::base::Face;
use crate::syntax::Span;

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
