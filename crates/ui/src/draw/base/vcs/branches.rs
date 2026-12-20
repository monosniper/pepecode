//! Окошко выбора ветки под кнопкой ветки в заголовке: строка набора, группы веток, подвал.

use crate::draw::base::{
    kit::{FOOT, Input},
    size,
};

/// Окошко при масштабе 1 (доска "Ветки"): ширина, строка набора, строка списка, шапка группы,
/// наибольшее число видимых строк, отступ списка от краёв.
pub(crate) const WIDTH: f32 = 420.0;
pub(crate) const QUERY: f32 = 40.0;
pub(crate) const ROW: f32 = 24.0;
const ROWS: usize = 16;
pub(crate) const INSET: f32 = 4.0;

/// Сколько строк из `count` видно в окошке веток на холсте высотой `height`.
pub fn branches_rows(scale: f32, height: usize, count: usize) -> usize {
    let (row, query, foot) = (size(ROW, scale), size(QUERY, scale), size(FOOT, scale));
    let room = height.saturating_sub(query + foot + 2 * size(INSET, scale) + 8);

    count.clamp(1, (room / row).clamp(1, ROWS))
}

/// Строка окошка веток.
pub enum BranchLine<'a> {
    /// Шапка группы.
    Group(&'a str),
    /// Ветка; `true` - текущая; совпавшие с набранным символы имени.
    Branch(&'a str, bool, &'a [usize]),
}

/// Окошко веток для отрисовки.
pub struct BranchesView<'a> {
    /// Левый край кнопки ветки: окошко встаёт под ней.
    pub left: f32,
    pub input: Input<'a>,
    pub lines: &'a [BranchLine<'a>],
    /// Верх списка в строках и выбранная строка.
    pub top: f64,
    pub picked: usize,
    /// Подпись подвала справа: сколько показано.
    pub counter: &'a str,
}
