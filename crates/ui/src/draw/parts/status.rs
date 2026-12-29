//! Строка статуса: путь файла, счётчики замечаний, сообщение, фоновая работа, пункты справа и
//! позиция курсора.

use crate::draw::parts::field::INLINE_FIELD_HEIGHT;

/// Высота строки статуса при масштабе 1 (`size-statusbar`).
pub const STATUS_BAR_HEIGHT: f32 = 24.0;

/// Размеры строки статуса при масштабе 1.
pub struct Status;

/// Тон сообщения в строке статуса (`pc-status-msg`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tone {
    #[default]
    Plain,
    /// Отказ или ошибка: цвет `error` и значок.
    Error,
    /// Работа сделана: галочка цвета `success`.
    Done,
}

impl Status {
    /// Отступ текста от краёв.
    pub const LEFT: f32 = 12.0;
    /// Промежуток между пунктами.
    pub const GAP: f32 = 12.0;
    /// Поле подложки нажимаемого пункта справа от его текста.
    pub const ITEM_PAD: f32 = 6.0;
    pub const ITEM_RADIUS: f32 = 4.0;
    /// Высота подложки нажимаемого пункта.
    pub const ITEM: f32 = INLINE_FIELD_HEIGHT;
    /// Сторона крестика, который останавливает работу, и его отступ от её подписи.
    pub const STOP: f32 = INLINE_FIELD_HEIGHT;
    pub const STOP_GAP: f32 = Self::ITEM_PAD;
}
