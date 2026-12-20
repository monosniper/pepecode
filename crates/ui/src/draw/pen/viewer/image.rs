//! Картинка во вкладке и SVG в предпросмотре справа: масштаб, сдвиг, панель масштаба внизу
//! посередине и кнопка проигрывания над кадром видео.

use std::sync::Arc;

use crate::{
    draw::hits::ZoomButton,
    picture::Picture,
    text::{Text, t},
};

/// Кнопки масштаба по порядку.
pub(crate) const ZOOM_BUTTONS: [ZoomButton; 4] = [
    ZoomButton::Out,
    ZoomButton::Toggle,
    ZoomButton::In,
    ZoomButton::Fit,
];
/// Панель масштаба (`vw-dock`): высота, отступ снизу, поля, промежуток между кнопками.
pub(crate) const DOCK: f32 = 36.0;
pub(crate) const DOCK_BOTTOM: f32 = 16.0;
pub(crate) const DOCK_PAD: f32 = 4.0;
pub(crate) const DOCK_GAP: f32 = 2.0;
/// Кнопка-значок 24, поле процентов 52x28, черта с полями 4.
pub(crate) const DOCK_BUTTON: f32 = 24.0;
pub(crate) const PERCENT: (f32, f32) = (52.0, 28.0);
pub(crate) const RULE: f32 = 9.0;
pub(crate) const FIT: &str = t(Text::Fit);
/// Кнопка проигрывания: диаметр.
pub(crate) const PLAY: f32 = 64.0;
/// Непрозрачность приглушения последней удачной картинки SVG под ошибкой разбора.
pub(crate) const MUTED: u32 = 0xc0;

/// Масштаб картинки и её точка (в пикселях картинки), стоящая в середине области.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    pub scale: f32,
    pub center: (f64, f64),
}

impl Zoom {
    /// Наименьший масштаб.
    pub const LEAST: f32 = 0.02;
    /// Наибольший масштаб.
    pub const MOST: f32 = 32.0;
}

/// Масштаб, при котором картинка `size` вписана в область `room` целиком, не крупнее 100%.
pub fn fit_zoom(size: (usize, usize), room: (usize, usize)) -> f32 {
    let (fitted, _) = crate::picture::fit(size, room);

    fitted as f32 / size.0.max(1) as f32
}

/// Какая картинка и как рисуется в этом кадре.
#[derive(Clone, Copy)]
pub struct ImageView<'a> {
    pub picture: &'a Arc<Picture>,
    pub zoom: Zoom,
    /// Кадр анимации.
    pub frame: usize,
    /// Картинка - кадр видео: поверх неё кнопка проигрывания.
    pub video: bool,
}
