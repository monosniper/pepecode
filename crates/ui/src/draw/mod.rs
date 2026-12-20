//! Кадр списком примитивов: владелец области кладёт в `Display`, что нарисовать, мерит текст
//! через `Fonts` под вид `Look`, а `Raster` исполняет список в точки теми же функциями, что и
//! `paint`.

pub mod base;
pub mod code;
mod display;
pub mod doc;
mod float;
mod fonts;
pub mod info;
pub mod pen;
mod raster;

pub use display::{Display, Item, Shown, Tint};
pub use float::{Chip, Signature, splitter};
pub use fonts::{Fonts, Line};
pub use raster::Raster;

pub use crate::draw::base::{
    Area, ChipLook, DocBlock, Elevation, Face, FieldSpot, FontBase, Icon, Input, MethodSign, Names,
    Rect, Size, Start, TextDecorations, file_icon, name_color,
};
use crate::{draw::base::blend, keys::Labels, theme::Theme};

/// Масштаб интерфейса (масштаб окна на размер шрифта из настроек) и размер кода к размеру шрифта
/// интерфейса.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub ui: f32,
    pub code: f32,
}

impl Scale {
    pub const USUAL: Scale = Scale { ui: 1.0, code: 1.0 };

    /// Размер `pixels` при масштабе 1 в пикселях, не меньше пикселя.
    pub fn size(self, pixels: f32) -> usize {
        crate::draw::base::size(pixels, self.ui)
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
pub struct Look {
    pub theme: Theme,
    pub scale: Scale,
    pub keys: Labels,
}

impl Look {
    /// Подложка поверх фона текста: `text` долей `alpha` из 255.
    pub fn on_text(&self, alpha: u32) -> u32 {
        blend(self.theme.background, self.theme.text, alpha)
    }

    /// Подложка на раме: `text` долей `alpha` из 255.
    pub fn on_frame(&self, alpha: u32) -> u32 {
        blend(self.theme.chrome, self.theme.text, alpha)
    }

    /// Высота строки кода.
    pub fn line(&self) -> usize {
        self.scale.line(Face::Code)
    }
}

/// Вид, пока настройки не опубликованы.
pub static USUAL: Look = Look {
    theme: Theme::DARK,
    scale: Scale::USUAL,
    keys: Labels::NONE,
};
