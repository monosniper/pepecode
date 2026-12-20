//! Шапка панели файлов (переключатель и кнопки) и подвал.

use crate::text::{Text, t};

/// Поле сегмента переключателя шапки.
pub(crate) const SEGMENT_PAD: f32 = 8.0;
/// Надпись кнопки настроек в подвале панели.
pub(crate) const SETTINGS: &str = t(Text::Settings);

/// Высота подвала панели (`size-head`).
pub fn footer_height(scale: f32) -> usize {
    crate::draw::base::size(crate::draw::base::HEAD, scale)
}

/// Шапка панели файлов: переключатель того, что в панели (надписи и счётчики, включённый
/// `on`), и кнопка нового файла справа.
#[derive(Clone, Copy)]
pub struct Head<'a> {
    pub segments: &'a [(String, Option<usize>)],
    pub on: usize,
    pub add: bool,
}

/// Нажимаемое место шапки панели.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadSpot {
    Segment(usize),
    Add,
    /// Спрятать панель файлов в полоску у края окна.
    Hide,
}
