//! Предпросмотр Markdown справа от редактора: документ на Onest по ДС, разложенный по
//! измеренной ширине слов.

use std::{collections::HashMap, sync::Arc};

use crate::draw::base::LaidOutLines;
use crate::markdown::{Block, Style};

/// Поля документа (`.md`: 8 32 24 24), отступ пункта и цитаты, поля кода, ячейки и строки
/// таблицы, промежутки между блоками - при масштабе 1.
pub(crate) const PAD_TOP: f32 = 8.0;
pub(crate) const PAD_RIGHT: f32 = 32.0;
pub(crate) const PAD_BOTTOM: f32 = 24.0;
pub(crate) const PAD_LEFT: f32 = 24.0;
pub(crate) const ITEM: f32 = 24.0;
pub(crate) const QUOTE: f32 = 16.0;
pub(crate) const MARK_GAP: f32 = 6.0;
pub(crate) const CODE_PAD: f32 = 4.0;
pub(crate) const PRE_PAD: (f32, f32) = (12.0, 16.0);
pub(crate) const PRE_RADIUS: f32 = 10.0;
pub(crate) const CELL_PAD: f32 = 12.0;
pub(crate) const ROW: f32 = 30.0;
pub(crate) const RULE: f32 = 16.0;
pub(crate) const GAP: f32 = 12.0;
pub(crate) const ITEM_GAP: f32 = 4.0;
pub(crate) const AFTER_HEADING: f32 = 8.0;
pub(crate) const BEFORE_HEADING: f32 = 12.0;

/// Шрифты предпросмотра по токенам ДС.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Type {
    /// `ui-prose`: Onest 14/22.
    Prose,
    /// Жирное в тексте: Onest 14/22, 600.
    Strong,
    /// Код в строке: JetBrains Mono 12.
    Code,
    /// Блок кода: JetBrains Mono 12/18.
    Pre,
    /// `ui-title-l`, `ui-subheading`, третий уровень и ниже - `ui-dialog`.
    H1,
    H2,
    H3,
    /// Шапка таблицы: Onest 12/18, 560; ячейка: Onest 13/18.
    Head,
    Cell,
}

pub(crate) mod image;
mod select;
mod table;

pub use select::MarkdownSpot;

/// Кусок строки одного шрифта и вида с левым краем от начала строки.
struct TextRun {
    text: String,
    kind: Type,
    style: Style,
    x: f32,
    /// Знак пункта: в текст документа не входит.
    mark: bool,
    /// Начало ячейки таблицы после первой: в скопированном тексте перед ним табуляция.
    cell: bool,
    url: Option<String>,
}

/// Строка документа: куски, левый край, верх от начала документа и высота в пикселях.
struct Line {
    pieces: Vec<TextRun>,
    left: f32,
    top: f32,
    height: f32,
    /// Глубина цитаты: черты слева.
    quoted: usize,
    /// Блок строки и сколько символов его текста в строках выше.
    block: usize,
    start: usize,
    /// Что стоит в скопированном тексте перед строкой: пусто у переноса по ширине, `\n` у
    /// жёсткого переноса и следующего пункта, строки кода или таблицы, `\n\n` у нового блока.
    separator: &'static str,
}

/// Подложка под строками: блок кода, черта под строкой таблицы или линейка.
#[derive(Clone, Copy, PartialEq)]
enum BlockBackground {
    /// Блок кода на `inset` с кольцом.
    Pre,
    /// Строка таблицы: черта снизу, у шапки - заметнее.
    Row {
        head: bool,
    },
    Rule,
    /// Картинка блока с этим номером: растр или заглушка.
    Picture(usize),
    Stand(usize),
}

/// Разложенный документ.
#[derive(Default)]
pub(crate) struct Document {
    /// Блоки, ширина и масштаб, по которым разложен документ: блоки держатся, чтобы их адрес
    /// не занял новый разбор.
    key: Option<(Arc<Vec<Block>>, usize, u32)>,
    lines: Vec<Line>,
    /// Подложки: вид, левый и правый край, верх и высота от начала документа.
    backgrounds: Vec<(BlockBackground, f32, f32, f32, f32)>,
    /// Куски строк, разложенные шейпером, когда строка впервые попала в окно.
    shaped: Vec<Option<Vec<LaidOutLines>>>,
    height: f32,
    /// Ширины слов по шрифту при масштабе `widths_scale`: живут между раскладками, правка
    /// документа меряет только новые слова.
    widths: HashMap<(Type, String), f32>,
    widths_scale: u32,
    pictures: image::ScaledImages,
    /// Прокрутка документа и левый верхний угол области в окне на последнем кадре.
    shift: f32,
    origin: (f64, f64),
}
