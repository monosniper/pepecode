//! Рисование кадра списком примитивов. Владелец области складывает в `DrawList` то, что нужно
//! нарисовать, измеряя текст через `Fonts` в стиле `UiStyle`, а `Raster` переносит список в точки
//! холста `Canvas`.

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
mod label;
#[cfg(any(test, feature = "drawn"))]
pub mod label_check;
pub mod layout;
#[cfg(test)]
mod long_texts;
mod overlays;
pub mod parts;
mod placed;
mod raster;
mod redraw;
pub mod scrollbar;
pub mod title;
pub mod work_counts;

/// База шрифтов системы. Приложение собирает её в фоне.
pub type FontDatabase = cosmic_text::fontdb::Database;
pub use cosmic_text::fontdb::Source as FontSource;

pub use canvas::blend;
pub use code::decorations::{LineFill, ProblemLine, TextDecorations};
pub use code::gutter::MethodIcon;
pub use display::{ClipKind, DrawList, DrawnText, Item, LineColors};
pub use docblock::DocBlock;
use fonts::face::LINE_HEIGHT;
pub use fonts::{Fonts, Line};
pub use fonts::{
    code_font::{BUILT_IN_CODE_FONT, CodeFontChoice, CodeFontInfo, CodeFontSearch, CodeFontStatus},
    face::{FONT_SIZE, Face},
};
pub use geom::{PixelRect, Rect, scaled};
pub use icons::{Icon, Size, file_icon, language_icon};
pub use label::{Align, CutLabel, Fit, Label, LabelRow, Paragraph, Run};
pub use overlays::{FloatingShape, Signature, TooltipLabel, divider, text_tooltip};
pub use parts::{ChipState, FieldLayout, InputView, NameColors, name_color};
pub use raster::Raster;
pub use redraw::FrameRaster;

use crate::{keys::ShortcutLabels, theme::Theme};

/// Масштаб интерфейса `ui` (масштаб окна, умноженный на размер шрифта из настроек) и во сколько раз
/// код крупнее шрифта интерфейса, `code`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub ui: f32,
    pub code: f32,
    /// Высота строки кода при масштабе 1: её задаёт шрифт кода (`Fonts::code_line`).
    pub code_line: f32,
}

/// Полоса, посередине которой стоит строка: левый и правый край, верх и высота.
pub type Row = ((f32, f32), i32, usize);

impl Scale {
    pub const DEFAULT: Scale = Scale {
        ui: 1.0,
        code: 1.0,
        code_line: LINE_HEIGHT,
    };

    /// Переводит размер при масштабе 1 в пиксели, не меньше одного.
    pub fn size(self, pixels: f32) -> usize {
        scaled(pixels, self.ui)
    }

    /// Высота строки начертания в пикселях.
    pub fn line(self, face: Face) -> usize {
        face.line_at(self)
    }

    /// Сторона значка в пикселях.
    pub fn icon(self, size: Size) -> f32 {
        size.width(self.ui)
    }

    /// Верх значка, стоящего посередине полосы с верхом `top` и высотой `height`.
    pub fn icon_top(self, size: Size, top: i32, height: usize) -> i32 {
        size.top(top, height, self.ui)
    }

    /// Рамка одной строки начертания `face` между краями `edges`, стоящей посередине полосы с
    /// верхом `top` и высотой `height`. Полоса, на которую места не хватило, пустая.
    pub fn row_frame(self, face: Face, (edges, top, height): Row) -> Rect {
        Rect {
            left: edges.0,
            top: self.centered(face, top, height),
            width: (edges.1 - edges.0).max(0.0),
            height: self.line(face),
        }
    }

    /// Верх строки начертания, стоящей посередине полосы с верхом `top` и высотой `height`.
    pub fn centered(self, face: Face, top: i32, height: usize) -> i32 {
        top + (height as i32 - self.line(face) as i32) / 2
    }
}

/// Стиль интерфейса: цвета, размеры и подписи клавиш.
#[derive(Clone, Debug, PartialEq)]
pub struct UiStyle {
    pub theme: Theme,
    pub scale: Scale,
    pub keys: ShortcutLabels,
    /// Номер вида шрифтов (`Fonts::version`): когда он другой, меняются места всего, что
    /// отмеряно текстом.
    pub fonts_version: u32,
}

impl UiStyle {
    /// Цвет подложки поверх фона текста: цвет `text` с непрозрачностью `alpha` из 255.
    pub fn on_text(&self, alpha: u32) -> u32 {
        blend(self.theme.background, self.theme.text, alpha)
    }

    /// Цвет подложки на фоне окна: цвет `text` с непрозрачностью `alpha` из 255.
    pub fn on_chrome(&self, alpha: u32) -> u32 {
        blend(self.theme.chrome, self.theme.text, alpha)
    }

    /// Высота строки кода.
    pub fn line(&self) -> usize {
        self.scale.line(Face::Code)
    }
}

/// Стиль до того, как опубликованы настройки.
pub static DEFAULT_STYLE: UiStyle = UiStyle {
    theme: Theme::DARK,
    scale: Scale::DEFAULT,
    keys: ShortcutLabels::NONE,
    fonts_version: 0,
};

/// Непрозрачность подложек поверх фона, доля цвета `text` из 255: под указателем (`fill-hover`), у
/// выбранного без фокуса и у свёрнутой строки (`fill-selected`), у нажатого и включённого
/// (`fill-active`).
pub const FILL_HOVER: u32 = 0x0d;
pub const FILL_SELECTED: u32 = 0x1c;
pub const FILL_ACTIVE: u32 = 0x29;
/// Непрозрачность волосяной черты (`line-hair`): доля цвета `text` из 255 поверх подложки.
pub const HAIRLINE_ALPHA: u32 = 0x17;
