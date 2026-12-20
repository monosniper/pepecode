//! Окна поиска посреди редактора: поиск файла по имени - строка запроса и список; поиск по
//! проекту - `grep`.

use crate::draw::base::{kit::FOOT, size};

pub(crate) mod grep;
mod grep_head;

pub use grep::{GrepRow, GrepView, grep_rows};

/// Окно поиска файла при масштабе 1 (`pc-pal`): ширина, отступ сверху, верхняя строка, строка
/// запроса, отступ списка, строка списка и промежуток между строками, наибольшее число строк.
pub(crate) const FILES_WIDTH: f32 = 720.0;
pub(crate) const FILES_TOP: f32 = 16.0;
pub(crate) const NAME_ROW: f32 = 30.0;
pub(crate) const QUERY: f32 = 44.0;
pub(crate) const LIST_PAD: f32 = 4.0;
pub(crate) const TALL: f32 = 36.0;
pub(crate) const ROW_GAP: f32 = 1.0;
const FILES_ROWS: usize = 10;

/// Сколько строк из `count` видно в окне поиска файла посреди области высотой `height`.
pub fn files_rows(scale: f32, height: usize, count: usize) -> usize {
    let pitch = size(TALL + ROW_GAP, scale);
    let top = size(FILES_TOP, scale);
    let fixed = size(NAME_ROW, scale) + size(QUERY, scale) + 2 * size(LIST_PAD, scale);
    let room = height.saturating_sub(fixed + size(FOOT, scale) + 2 * top);

    count.clamp(1, (room / pitch).clamp(1, FILES_ROWS))
}

/// Строка списка поиска файла: путь (по нему цвет имени), имя, каталог, номера символов
/// набранного в имени и место перехода в файле.
pub struct FileRow<'a> {
    pub path: &'a std::path::Path,
    pub name: &'a str,
    pub dir: &'a str,
    pub letters: &'a [usize],
    pub place: Option<pepe_core::Cursor>,
}

/// Окно поиска файла для отрисовки.
pub struct FilesView<'a, 'r> {
    pub input: crate::draw::base::Input<'a>,
    /// Строк в списке; строку по номеру даёт `row_at`, спрашиваются только видимые.
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> FileRow<'r>,
    /// Верх списка в строках, дробный: список едет плавно.
    pub top: f64,
    pub picked: usize,
    /// Надпись на месте пустого списка и сводка в подвале справа.
    pub empty: &'a str,
    pub total: &'a str,
}
