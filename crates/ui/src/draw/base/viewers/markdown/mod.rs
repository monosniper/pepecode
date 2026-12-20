//! Предпросмотр Markdown справа от редактора: документ на Onest по ДС, разложенный по
//! измеренной ширине слов.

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

pub(crate) mod image;
mod select;
mod table;

pub use select::MarkdownSpot;
