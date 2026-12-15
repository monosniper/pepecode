//! Общие элементы интерфейса, из которых собираются экраны `paint/*`. Экраны берут их только
//! через этот перечень; элементы-методы отрисовщика (`Painter`) лежат в файле своего элемента.

/// Кнопки без рамки (`Ghost`: `icon_button`, `labeled_button`) и с заливкой (`Solid`).
mod button;
/// Холст кадра: область, заливка, рамки, скругления, тень, затемнение, смешение цветов, волна.
mod canvas;
/// Плашка-подсказка (`chip`), подсказка кнопки под указателем (`button_tip`) и подсказка
/// у точки (`point_tip`).
mod chip;
/// Поле ввода: место, текст с выделением и курсором, рамка, попадание; строка набора
/// (`query_bar`).
mod field;
/// Поднятые поверхности: тень, кольцо, верхний свет, затемнение, подложка окошка
/// (`backdrop`), место окошка у точки (`anchor`).
mod float;
/// Кольцо фокуса (`focus_ring`).
mod focus_ring;
/// Карта попаданий кадра: `Target`, роли, подсказки, слои, части окна.
mod hits;
/// Значки набора ДС и типов файлов: растры, `file_sign`, `icon_badge`.
mod icons;
/// Клавиша-подсказка (`kbd`).
mod kbd;
/// Плашка сочетания вкладки "Клавиши" (`key_chip`).
mod key_chip;
/// Кэш разложенных подписей интерфейса.
mod labels;
/// Список: каркас, строка (`list_row`) и её кнопка (`row_button`), пустой список, строка кода
/// (`code_in_row`), подвал.
mod list;

pub(in crate::paint) use button::{CHECK, Fill, Ghost, Solid};
pub use canvas::{Area, Canvas};
pub(crate) use canvas::{blend, squiggle};
pub(crate) use chip::{CHIP, CHIP_GAP, CHIP_PAD};
pub use field::{FieldSpot, Input};
pub(in crate::paint) use field::{FieldState, Frame};
pub use float::Elevation;
pub(in crate::paint) use float::anchor;
pub(crate) use float::{Shadows, TOPLIGHT, anchor_by, dark};
pub(in crate::paint) use hits::Role;
pub use hits::{
    BarButton, EmptyItem, FindButton, Hits, PointerHit, SearchToggle, Target, Tip, WelcomeSpot,
    Zone, ZoomButton,
};
pub(crate) use hits::{Layer, TipWait};
pub(in crate::paint) use icons::BADGE;
pub(crate) use icons::Rasters;
pub use icons::{Icon, Size, file as file_icon};
pub use key_chip::ChipLook;
pub(in crate::paint) use key_chip::{KEY_CHIP, KeyChip};
pub(in crate::paint) use labels::{Labels, label};
pub(in crate::paint) use list::{
    FOOT, ListRow, ListSurface, Mark, NOTHING, ROW_BUTTON_ROOM, list_part, visible_rows,
};
