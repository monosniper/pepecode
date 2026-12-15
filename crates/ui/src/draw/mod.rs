//! Кадр списком примитивов: владелец области кладёт в `Display`, что нарисовать, мерит текст
//! через `Fonts` под вид `Look`, а `Raster` исполняет список в точки теми же функциями, что и
//! `paint`.

mod display;
mod fonts;
mod raster;

pub use display::{Display, Item, Shown, Tint};
pub use fonts::{Fonts, Line};
pub use raster::Raster;

pub use crate::paint::{Area, Face, FontBase, Icon, Size, file_icon};
use crate::{keys::Labels, theme::Theme};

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
        crate::paint::size(pixels, self.ui)
    }

    /// Высота строки начертания в пикселях.
    pub fn line(self, face: Face) -> usize {
        face.line_at(self.ui, self.code)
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
