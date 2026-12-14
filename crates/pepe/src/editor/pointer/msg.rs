//! Сообщения `Mouse` и их данные: кнопка, сдвиг колеса как его дало окно, что сделали колесо
//! или тачпад.

use crate::app::{
    Answer, Layers,
    ask::{Message, Ticket},
};

/// Сообщение указателю (C27): ввод от цикла, отмена протяжки от `Keymap`.
#[derive(Debug)]
pub(crate) enum MouseMsg {
    /// Нажатие кнопки в точке окна `at`; `layers` - активные слои всех компонентов.
    Press {
        button: Button,
        at: (f64, f64),
        layers: Layers,
    },
    /// Отпускание кнопки в точке окна `at`.
    Release {
        button: Button,
        #[expect(dead_code, reason = "место отпускания читает протяжка (Т21б)")]
        at: (f64, f64),
    },
    /// Указатель сдвинулся в точку окна `at`.
    Moved {
        at: (f64, f64),
        #[expect(dead_code, reason = "слои под указателем читает наведение (Т21в)")]
        layers: Layers,
    },
    /// Колесо или тачпад.
    Wheel {
        delta: Scroll,
        #[expect(dead_code, reason = "слои под колесом читает цель колеса (Т21в)")]
        layers: Layers,
    },
    /// Esc при протяжке (слой `Drag`): протяжка снята, отмена - её владельцу.
    CancelDrag,
}

/// Кнопка мыши.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

/// Сдвиг колеса или тачпада, как его дало окно: вбок и вдоль, в щелчках колеса или в пикселях
/// пальцев; `ended` - пальцы оторваны.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Scroll {
    pub(crate) across: f64,
    pub(crate) along: f64,
    pub(crate) pixels: bool,
    pub(crate) ended: bool,
}

/// Что сделали колесо или тачпад, в строках.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WheelInput {
    /// Щелчок колеса: путь доезда.
    Push(f64),
    /// Движение пальцев: путь сразу.
    Drag(f64),
    /// Пальцы оторваны: дальше - инерция.
    Release,
}

impl Message for MouseMsg {
    fn answered(_: Ticket, _: Answer) -> Option<Self> {
        None
    }
}
