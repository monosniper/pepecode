//! Общие элементы интерфейса, из которых собираются экраны `paint/*`. Экраны берут их только
//! через этот перечень; элементы-методы отрисовщика (`Painter`) лежат в файле своего элемента.

/// Кнопки без рамки (`Ghost`: `icon_button`, `labeled_button`) и с заливкой (`Solid`).
pub(crate) mod button;
/// Холст кадра: область, заливка, рамки, скругления, тень, затемнение, смешение цветов, волна.
mod canvas;
/// Плашка-подсказка (`chip`), подсказка кнопки под указателем (`button_tip`) и подсказка
/// у точки (`point_tip`).
mod chip;
/// Поле ввода: место, текст с выделением и курсором, рамка, попадание; строка набора
/// (`query_bar`).
pub(crate) mod field;
/// Поднятые поверхности: тень, кольцо, верхний свет, затемнение, подложка окошка
/// (`backdrop`), место окошка у точки (`anchor`).
mod float;
/// Кольцо фокуса (`focus_ring`).
pub(crate) mod focus_ring;
/// Карта попаданий кадра: `Target`, роли, подсказки, слои, части окна.
mod hits;
/// Значки набора ДС и типов файлов: растры, `file_sign`, `icon_badge`.
mod icons;
/// Клавиша-подсказка (`kbd`).
pub(crate) mod kbd;
/// Плашка сочетания вкладки "Клавиши" (`key_chip`).
pub(crate) mod key_chip;
/// Кэш разложенных подписей интерфейса.
mod labels;
/// Список: каркас, строка (`list_row`) и её кнопка (`row_button`), пустой список, строка кода
/// (`code_in_row`), подвал.
pub(crate) mod list;

pub use button::{CHECK, Fill};
pub(crate) use button::{Ghost, Solid};
pub use canvas::{Area, Canvas};
pub(crate) use canvas::{blend, squiggle};
pub(crate) use chip::{CHIP, CHIP_GAP, CHIP_PAD};
pub(crate) use field::FieldState;
pub use field::{FieldSpot, Frame, Input};
pub use float::Elevation;
pub use float::anchor_by;
pub(crate) use float::{HAIR, Shadows, TOPLIGHT, anchor, dark, scrim};
pub(crate) use hits::Role;
pub use hits::{
    BarButton, EmptyItem, FindButton, Hits, PointerHit, SearchToggle, Target, Tip, WelcomeSpot,
    Zone, ZoomButton,
};
pub(crate) use hits::{Layer, TipWait};
pub(crate) use icons::{BADGE, Rasters, kind};
pub use icons::{Icon, Size, file as file_icon};
pub(crate) use key_chip::KeyChip;
pub use key_chip::{ChipLook, KEY_CHIP};
pub(crate) use labels::{Labels, label};
pub use list::{FOOT, ListSurface, Mark, NOTHING, ROW_BUTTON_ROOM, visible_rows};
pub(crate) use list::{ListRow, list_part};
