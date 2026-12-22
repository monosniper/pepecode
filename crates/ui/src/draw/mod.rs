//! Кадр списком примитивов: владелец области кладёт в `DrawList`, что нарисовать, мерит текст
//! через `Fonts` в стиле `UiStyle`, а `Raster` исполняет список в точки на холсте `Canvas`.

pub mod buttons;
mod canvas;
pub mod code;
mod display;
pub mod docblock;
#[cfg(any(test, feature = "drawn"))]
pub mod draw_log;
mod fonts;
mod geom;
pub mod hover_card;
mod icons;
pub mod layout;
mod overlays;
pub mod parts;
mod raster;
pub mod scrollbar;
pub mod title;
pub mod work_counts;

/// База шрифтов системы: приложение собирает её в фоне.
/// Набор шрифтов.
pub type FontDatabase = cosmic_text::fontdb::Database;

pub use canvas::blend;
pub use code::decorations::{ProblemLine, TextDecorations};
pub use code::gutter::MethodIcon;
pub use display::{DrawList, DrawnText, Item, LineColors};
pub use docblock::DocBlock;
pub use fonts::face::{FONT_SIZE, Face, line_height};
pub use fonts::{Fonts, Line};
pub use geom::{PixelRect, Rect, scaled};
pub use icons::{Icon, Size, file_icon};
pub use overlays::{FloatingShape, Signature, TooltipLabel, divider};
pub use parts::{ChipState, FieldLayout, InputView, NameColors, name_color};
pub use raster::Raster;

use crate::{keys::ShortcutLabels, theme::Theme};

/// Масштаб интерфейса (масштаб окна на размер шрифта из настроек) и размер кода к размеру шрифта
/// интерфейса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub ui: f32,
    pub code: f32,
}

impl Scale {
    pub const DEFAULT: Scale = Scale { ui: 1.0, code: 1.0 };

    /// Размер `pixels` при масштабе 1 в пикселях, не меньше пикселя.
    pub fn size(self, pixels: f32) -> usize {
        scaled(pixels, self.ui)
    }

    /// Высота строки начертания в пикселях.
    pub fn line(self, face: Face) -> usize {
        face.line_at(self.ui, self.code)
    }

    /// Сторона значка в пикселях.
    pub fn icon(self, size: Size) -> f32 {
        size.width(self.ui)
    }

    /// Верх значка посередине полосы с верхом `top` и высотой `height`.
    pub fn icon_top(self, size: Size, top: i32, height: usize) -> i32 {
        size.top(top, height, self.ui)
    }

    /// Верх строки начертания посередине полосы с верхом `top` и высотой `height`.
    pub fn centered(self, face: Face, top: i32, height: usize) -> i32 {
        top + (height as i32 - self.line(face) as i32) / 2
    }
}

/// Вид интерфейса: цвета, размеры и подписи клавиш.
#[derive(Clone, Debug, PartialEq)]
pub struct UiStyle {
    pub theme: Theme,
    pub scale: Scale,
    pub keys: ShortcutLabels,
}

impl UiStyle {
    /// Подложка поверх фона текста: `text` долей `alpha` из 255.
    pub fn on_text(&self, alpha: u32) -> u32 {
        blend(self.theme.background, self.theme.text, alpha)
    }

    /// Подложка на фоне окна: `text` долей `alpha` из 255.
    pub fn on_chrome(&self, alpha: u32) -> u32 {
        blend(self.theme.chrome, self.theme.text, alpha)
    }

    /// Высота строки кода.
    pub fn line(&self) -> usize {
        self.scale.line(Face::Code)
    }
}

/// Вид, пока настройки не опубликованы.
pub static DEFAULT_STYLE: UiStyle = UiStyle {
    theme: Theme::DARK,
    scale: Scale::DEFAULT,
    keys: ShortcutLabels::NONE,
};

/// Подложки поверх фона (доли `text` из 255): под указателем (`fill-hover`), выбранное без
/// фокуса и фон свёрнутой строки (`fill-selected`), нажатое и включённое (`fill-active`).
pub const FILL_HOVER: u32 = 0x0d;
pub const FILL_SELECTED: u32 = 0x1c;
pub const FILL_ACTIVE: u32 = 0x29;
/// Волосяная черта (`line-hair`): доля `text` из 255 поверх подложки.
pub const HAIRLINE_ALPHA: u32 = 0x17;
