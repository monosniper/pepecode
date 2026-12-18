//! Вид вкладки не текста: места нажатия.

use crate::paint::ZoomButton;

/// Место вида под нажатием.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewSpot {
    /// Кнопка проигрывателя на кадре видео.
    Play,
    /// Кнопка проигрывателя в полосе над видом.
    Player,
    Zoom(ZoomButton),
    /// Сама картинка: начало протяжки.
    Picture,
    /// Кнопка распаковки архива.
    Unpack,
}
