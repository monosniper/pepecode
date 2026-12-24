//! Картинка во вкладке и SVG в предпросмотре справа: состояние масштаба, размеры панели масштаба
//! внизу и кнопки проигрывания над кадром видео.

use std::sync::Arc;

use crate::{draw::buttons::ZoomButton, picture::Picture, text::UiText};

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
pub(crate) const FIT: UiText = UiText::Fit;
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
    let ratio = |room: usize, side: usize| room.max(1) as f32 / side.max(1) as f32;

    ratio(area.0, size.0).min(ratio(area.1, size.1)).min(1.0)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_picture_is_inside_the_room() {
        assert_eq!(fit_zoom((100, 50), (400, 400)), 1.0);
        assert_eq!(fit_zoom((800, 400), (400, 400)), 0.5);
        for size in [(100, 16_000), (16_000, 100), (333, 1001), (1, 16_000)] {
            let zoom = fit_zoom(size, (1000, 1000));
            let sides = (size.0 as f32 * zoom, size.1 as f32 * zoom);
            assert!(
                sides.0 <= 1000.5 && sides.1 <= 1000.5,
                "{size:?}: {sides:?}"
            );
            assert!(sides.0.max(sides.1) > 999.0);
        }
    }
}
