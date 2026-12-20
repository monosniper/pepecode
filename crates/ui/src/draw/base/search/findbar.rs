//! Окошко поиска по файлу в правом верхнем углу редактора, как в IDEA: кнопка строки замены,
//! строка ввода, переключатели, счётчик найденного, кнопки к предыдущему, следующему и
//! закрытия; под ним - строка замены с полем и кнопками "заменить" и "заменить все".

use crate::draw::base::kit::{FindButton, Icon};
use crate::keys::Act;
use crate::text::{Text, t};

/// Размеры при масштабе 1 (`pc-search.is-floating`): ширина окошка и высота его строки, поля
/// слева и справа, отступ от верха и от полосы прокрутки, кнопка-значок, промежуток.
pub(crate) const WIDTH: f32 = 560.0;
pub(crate) const HEIGHT: f32 = 36.0;
pub(crate) const LEFT: f32 = 6.0;
pub(crate) const RIGHT: f32 = 4.0;
pub(crate) const TOP: f32 = 8.0;
pub(crate) const AWAY: f32 = 22.0;
pub(crate) const BUTTON: f32 = 24.0;
pub(crate) const GAP: f32 = 4.0;
/// Самый широкий счётчик: место под него не зависит от числа найденного.
pub(crate) const WIDEST: &str = t(Text::NoMatchesTitle);

/// Кнопки окошка по порядку и их действия.
pub(crate) const BUTTONS: [(FindButton, Icon, Act); 3] = [
    (FindButton::Previous, Icon::ArrowUp, Act::FindPrev),
    (FindButton::Next, Icon::ArrowDown, Act::FindNext),
    (FindButton::Close, Icon::X, Act::CommonCancel),
];

/// Окошко поиска по файлу для отрисовки.
pub struct FindView<'a> {
    pub input: crate::draw::base::Input<'a>,
    /// Поле замены, если строка замены открыта; клавиши у него, а не у поля поиска - `on_replace`.
    pub replace: Option<crate::draw::base::Input<'a>>,
    pub on_replace: bool,
    /// Клавиши у окошка: у поля с клавишами - кольцо фокуса и курсор.
    pub focus: bool,
    /// Включены ли учёт регистра, целое слово и регулярное выражение.
    pub switches: [bool; 3],
    /// Номер выделенного вхождения от нуля, если оно выделено, и число вхождений; `None` -
    /// искать нечего.
    pub counter: Option<(Option<usize>, usize)>,
    /// Ошибка в выражении - на месте счётчика.
    pub bad: Option<&'a str>,
}
