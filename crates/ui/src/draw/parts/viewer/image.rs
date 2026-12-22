//! Картинка во вкладке и SVG в предпросмотре справа: состояние масштаба, размеры панели масштаба
//! внизу и кнопки проигрывания над кадром видео.

use std::sync::Arc;

use crate::{
    draw::buttons::ZoomButton,
    picture::Picture,
    text::{UiText, t},
};

/// Кнопки панели масштаба по порядку.
pub(crate) const ZOOM_BUTTONS: [ZoomButton; 4] = [
    ZoomButton::Out,
    ZoomButton::Toggle,
    ZoomButton::In,
    ZoomButton::Fit,
];
/// Панель масштаба (`vw-dock`): высота, отступ снизу, поля, промежуток между кнопками.
pub(crate) const ZOOM_BAR_HEIGHT: f32 = 36.0;
pub(crate) const ZOOM_BAR_BOTTOM: f32 = 16.0;
pub(crate) const ZOOM_BAR_PAD: f32 = 4.0;
pub(crate) const ZOOM_BAR_GAP: f32 = 2.0;
/// Сторона кнопки-значка, размер поля процентов, ширина черты вместе с полями.
pub(crate) const ZOOM_BAR_BUTTON: f32 = 24.0;
pub(crate) const PERCENT: (f32, f32) = (52.0, 28.0);
pub(crate) const RULE: f32 = 9.0;
pub(crate) const FIT: &str = t(UiText::Fit);
/// Диаметр кнопки проигрывания.
pub(crate) const PLAY: f32 = 64.0;
/// Непрозрачность слоя, который приглушает последнюю удачную картинку SVG, когда разобрать новую не
/// удалось.
pub(crate) const MUTED: u32 = 0xc0;

/// Масштаб картинки и точка в её пикселях, которая стоит посередине области.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomState {
    pub scale: f32,
    pub center: (f64, f64),
}

impl ZoomState {
    pub const MIN: f32 = 0.02;
    pub const MAX: f32 = 32.0;
}

/// Масштаб, при котором картинка размера `size` помещается в область `area` целиком, но не крупнее
/// 100%.
pub fn fit_zoom(size: (usize, usize), area: (usize, usize)) -> f32 {
    let (fitted_width, _) = crate::picture::fit(size, area);

    fitted_width as f32 / size.0.max(1) as f32
}

/// Какую картинку и как рисовать в этом кадре.
#[derive(Clone, Copy)]
pub struct ImageView<'a> {
    pub picture: &'a Arc<Picture>,
    pub zoom: ZoomState,
    /// Номер кадра анимации.
    pub frame: usize,
    /// Картинка - это кадр видео: поверх неё нужна кнопка проигрывания.
    pub video: bool,
}
