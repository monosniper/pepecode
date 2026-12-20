//! Вкладка архива: карточка (значок, имя, сведения, кнопка распаковки) и таблица файлов
//! с шапкой "Имя / Размер".

use crate::draw::base::{
    Notice,
    kit::{Area, BADGE},
    row_height, size,
};

/// Поля карточки и таблицы от краёв просмотра (`space-4`), промежуток между ними (`space-3`).
pub(crate) const MARGIN: f32 = 16.0;
pub(crate) const BETWEEN: f32 = 12.0;
/// Карточка: поля, скругление (`radius-lg`).
pub(crate) const CARD_PAD: f32 = 12.0;
pub(crate) const RADIUS: f32 = 10.0;
/// Высота кнопки распаковки.
pub(crate) const BUTTON: f32 = 28.0;
/// Поля строк таблицы и промежуток значка и имени.
pub(crate) const CELL_PAD: f32 = 12.0;
pub(crate) const ICON_GAP: f32 = 6.0;

/// Что рисуется во вкладке архива.
pub struct ArchiveSheet<'a> {
    pub name: &'a str,
    pub summary: &'a str,
    pub button: &'a str,
    /// Идёт распаковка: кнопка отключена.
    pub busy: bool,
    /// Файлы: путь и подпись размера.
    pub entries: &'a [(String, String)],
    /// Прокрутка таблицы в строках.
    pub top: f64,
    /// Надпись на месте таблицы: список читается или не прочитан.
    pub notice: Option<&'a Notice>,
}

/// Высота карточки при масштабе `scale`.
pub(crate) fn card_height(scale: f32) -> usize {
    2 * size(CARD_PAD, scale) + size(BADGE, scale)
}

/// Верх строк таблицы: под карточкой и шапкой таблицы.
pub(crate) fn list_top(scale: f32) -> usize {
    size(MARGIN, scale) + card_height(scale) + size(BETWEEN, scale) + row_height(scale)
}

/// Сколько строк таблицы архива помещается в области `area`.
pub fn archive_rows(area: Area, scale: f32) -> usize {
    let room = area
        .height
        .saturating_sub(list_top(scale) + size(MARGIN, scale));

    room / row_height(scale)
}
