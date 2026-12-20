//! Окно поиска по проекту: строка запроса с переключателями (при замене - и поле замены с
//! кнопкой), список найденного по файлам (при замене - с флажками файлов и заменой в строках)
//! и предпросмотр файла выбранной строки.

use std::borrow::Cow;

use super::LIST_PAD;
use crate::draw::base::{kit::FOOT, size};

/// Окно поиска по проекту при масштабе 1: наибольшие ширина и высота, поле от краёв области,
/// шапка, поле запроса и полоса вокруг него, ширина списка, строка списка, шапка
/// предпросмотра, колонка номеров строк.
pub(crate) const GREP_WIDTH: f32 = 1160.0;
pub(crate) const GREP_HEIGHT: f32 = 740.0;
pub(crate) const GREP_MARGIN: f32 = 12.0;
pub(crate) const HEAD: f32 = 36.0;
pub(crate) const FIELD: f32 = 32.0;
pub(crate) const FIELD_BAND: f32 = 44.0;
pub(crate) const LIST_WIDTH: f32 = 464.0;
pub(crate) const ROW: f32 = 24.0;
pub(crate) const PEEK_HEAD: f32 = 32.0;
pub(crate) const NUMBER: f32 = 36.0;

/// Строка списка поиска по проекту.
pub enum GrepRow<'a> {
    /// Файл: путь (по нему цвет имени), имя, каталог, сколько в нём найдено и, при замене,
    /// отмечен ли он к замене.
    File {
        path: &'a std::path::Path,
        name: &'a str,
        dir: &'a str,
        count: usize,
        checked: Option<bool>,
    },
    /// Найденная строка: номер, текст (при замене - с заменой на месте найденного), цвета
    /// подсветки (байты) и найденное или замена (символы).
    Hit {
        line: usize,
        text: Cow<'a, str>,
        colors: Cow<'a, [crate::syntax::Span]>,
        found: (usize, usize),
    },
}

/// Окно поиска по проекту для отрисовки.
pub struct GrepView<'a, 'r> {
    pub input: crate::draw::base::Input<'a>,
    /// Поле замены, если окно открыто заменой; клавиши у него - `on_replace`.
    pub replace: Option<crate::draw::base::Input<'a>>,
    pub on_replace: bool,
    /// Включены ли учёт регистра, целое слово и регулярное выражение.
    pub switches: [bool; 3],
    /// Ошибка в выражении - красным вместо сводки.
    pub bad: bool,
    /// Клавиши у поля запроса, а не у предпросмотра.
    pub focus: bool,
    pub count: usize,
    pub row_at: &'a dyn Fn(usize) -> GrepRow<'r>,
    pub top: f64,
    pub picked: usize,
    /// Сводка справа в поле запроса ("13 совпадений · 7 файлов", "ищу…").
    pub status: &'a str,
    /// Надпись на месте пустого списка и близкое имя, которое можно искать вместо набранного.
    pub empty: &'a str,
    pub guess: Option<&'a str>,
    /// Подвал справа: найдено больше показанного.
    pub more: &'a str,
    /// Файл предпросмотра: каталог, имя и номер строки.
    pub place: Option<(&'a str, &'a str, usize)>,
}

/// Строк списка окошка поиска по проекту в области текста высотой `height`.
pub fn grep_rows(scale: f32, height: usize) -> usize {
    let pad = size(LIST_PAD, scale);

    (grep_body(scale, height).saturating_sub(2 * pad) / size(ROW, scale)).max(1)
}

/// Высота тела окошка поиска по проекту (список и предпросмотр) в области высотой `height`.
pub(crate) fn grep_body(scale: f32, height: usize) -> usize {
    let margin = size(GREP_MARGIN, scale);
    let height = size(GREP_HEIGHT, scale).min(height.saturating_sub(2 * margin));
    let taken = size(HEAD, scale) + size(FIELD_BAND, scale) + size(FOOT, scale);

    height.saturating_sub(taken)
}
