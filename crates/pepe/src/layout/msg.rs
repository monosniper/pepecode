//! Сообщения `Layout` и хранимая раскладка окна (`Split`).

use crate::app::ask::{Asker, Message, Ticket};
use crate::layout::Layout;

/// Хранимая раскладка окна; части окна из неё и состояния компонентов выводит кадр
/// (`frame::derive`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Split {
    /// Ширина панели файлов в пикселях до масштабирования; ноль - панель спрятана.
    pub(crate) panel: f32,
    /// Открыт проект: спрятанная панель оставляет полоску у края окна.
    pub(crate) project: bool,
    /// Во сколько раз интерфейс крупнее исходного: из размера шрифта в настройках.
    pub(crate) zoom: f32,
    /// Ширина колонки авторов строк в пикселях до масштабирования, когда колонка есть.
    pub(crate) blame_width: f32,
    /// Доля места редактора под предпросмотром Markdown.
    pub(crate) share: f32,
}

/// Граница, которую тянут мышью.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sizing {
    /// Панели файлов.
    Panel,
    /// Колонки авторов строк.
    Blame,
    /// Предпросмотра Markdown.
    Preview,
}

/// Сообщение раскладке окна.
#[derive(Debug)]
pub(crate) enum LayoutMsg {
    /// Граница `sizing` идёт к точке `at` окна по горизонтали; у колонки авторов `at` - от её
    /// левого края.
    Pull { sizing: Sizing, at: f64 },
    /// Двойное нажатие на границе: размер по умолчанию.
    ResetSize(Sizing),
    /// Показанная панель файлов прячется в полоску, спрятанная возвращается прежней ширины.
    FlipPanel,
    /// Спрятанная панель файлов возвращается прежней ширины.
    ShowPanel,
    /// Часть сеанса: `hidden`, если панель файлов спрятана.
    Keep { asker: Asker<Layout> },
    /// Ответ по билету: вопросов он не задаёт, ответ отбрасывается.
    #[expect(dead_code, reason = "вопросов не задаёт")]
    Answered(Ticket, crate::app::Answer),
}

impl Message for LayoutMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(LayoutMsg::Answered(ticket, answer))
    }
}
