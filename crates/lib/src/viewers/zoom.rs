//! Масштаб и сдвиг картинки во вкладке и SVG в предпросмотре справа. Колесо меняет масштаб вокруг
//! указателя, перетаскивание сдвигает картинку, есть кнопки; у картинки во вкладке работают ещё
//! клавиши `+`, `-` и `0`.

use pepe_ui::{
    draw::{buttons::ZoomButton, parts::ZoomState},
    keys::KeyAction,
};

use crate::viewers::picture::Picture;

/// Во сколько раз меняет масштаб одно нажатие кнопки.
pub const ZOOM_STEP: f32 = 1.25;
/// Во сколько раз меняет масштаб одна строка прокрутки колеса или тачпада.
pub const PER_LINE: f32 = 1.08;

/// Масштабируемая картинка показанной вкладки. `chosen_zoom` - масштаб, который выбрал пользователь
/// (`None` - картинка вписана), `zoom` - действующий, `origin` - левый верхний угол области от угла
/// редактора.
pub struct PictureZoom {
    size: (usize, usize),
    chosen_zoom: Option<ZoomState>,
    pub zoom: ZoomState,
    viewport_size: (usize, usize),
    origin: (f64, f64),
}

/// Изменение масштаба или сдвига картинки клавишей, кнопкой, колесом или перетаскиванием.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoomOp {
    /// Изменить масштаб в столько раз вокруг точки, заданной от угла редактора; `None` - вокруг
    /// середины области.
    By(f32, Option<(f64, f64)>),
    /// Вписанную картинку показать в 100%, любую другую - вписать.
    Toggle,
    Fit,
    /// Сдвинуть перетаскиванием на столько пикселей окна.
    Pan((f64, f64)),
}

impl From<ZoomButton> for ZoomOp {
    fn from(button: ZoomButton) -> Self {
        match button {
            ZoomButton::Out => ZoomOp::By(1.0 / ZOOM_STEP, None),
            ZoomButton::Toggle => ZoomOp::Toggle,
            ZoomButton::In => ZoomOp::By(ZOOM_STEP, None),
            ZoomButton::Fit => ZoomOp::Fit,
        }
    }
}

/// Масштаб картинки клавишей: `+` и `=` - крупнее, `-` - мельче, `0` - вписать или 100%.
pub fn zoom_key(action: KeyAction) -> Option<ZoomOp> {
    match action {
        KeyAction::ViewZoomIn => Some(ZoomOp::By(ZOOM_STEP, None)),
        KeyAction::ViewZoomOut => Some(ZoomOp::By(1.0 / ZOOM_STEP, None)),
        KeyAction::ViewZoomToggle => Some(ZoomOp::Toggle),
        _ => None,
    }
}

impl PictureZoom {
    /// Картинка `picture` с заданным масштабом `chosen_zoom` в области `viewport_size` с углом
    /// `origin`.
    pub fn new(
        picture: &Picture,
        chosen_zoom: Option<ZoomState>,
        viewport_size: (usize, usize),
        origin: (f64, f64),
    ) -> Self {
        Self {
            size: (picture.width, picture.height),
            chosen_zoom,
            zoom: zoom_in(picture, chosen_zoom, viewport_size),
            viewport_size,
            origin,
        }
    }

    /// Выбранный масштаб после изменения `op`; `None` - картинка вписана целиком.
    pub fn apply(&self, op: ZoomOp) -> Option<ZoomState> {
        match op {
            ZoomOp::By(factor, pointer) => {
                let middle = (
                    self.viewport_size.0 as f64 / 2.0,
                    self.viewport_size.1 as f64 / 2.0,
                );
                let anchor = pointer.map_or(middle, |pointer| {
                    (pointer.0 - self.origin.0, pointer.1 - self.origin.1)
                });
                Some(zoomed(
                    self.zoom,
                    factor,
                    anchor,
                    self.viewport_size,
                    self.size,
                ))
            }
            ZoomOp::Toggle => {
                let center = (self.size.0 as f64 / 2.0, self.size.1 as f64 / 2.0);
                self.chosen_zoom
                    .is_none()
                    .then_some(ZoomState { scale: 1.0, center })
            }
            ZoomOp::Fit => None,
            ZoomOp::Pan(distance) => {
                let scale = f64::from(self.zoom.scale);
                let (x, y) = self.zoom.center;
                let center = clamp((x - distance.0 / scale, y - distance.1 / scale), self.size);
                Some(ZoomState {
                    center,
                    ..self.zoom
                })
            }
        }
    }
}

/// Масштаб `zoom` картинки размером `size`, изменённый в `factor` раз так, что точка `anchor`
/// области размером `viewport_size` остаётся на месте.
fn zoomed(
    zoom: ZoomState,
    factor: f32,
    anchor: (f64, f64),
    viewport_size: (usize, usize),
    size: (usize, usize),
) -> ZoomState {
    let old_scale = zoom.scale.clamp(ZoomState::MIN, ZoomState::MAX);
    let scale = (old_scale * factor).clamp(ZoomState::MIN, ZoomState::MAX);
    let middle = (viewport_size.0 as f64 / 2.0, viewport_size.1 as f64 / 2.0);
    let (old_scale, new_scale) = (f64::from(old_scale), f64::from(scale));
    let picture_point = (
        zoom.center.0 + (anchor.0 - middle.0) / old_scale,
        zoom.center.1 + (anchor.1 - middle.1) / old_scale,
    );
    let center = (
        picture_point.0 - (anchor.0 - middle.0) / new_scale,
        picture_point.1 - (anchor.1 - middle.1) / new_scale,
    );

    ZoomState {
        scale,
        center: clamp(center, size),
    }
}

/// Не даёт середине области выйти за края картинки размером `size`.
fn clamp(center: (f64, f64), size: (usize, usize)) -> (f64, f64) {
    (
        center.0.clamp(0.0, size.0 as f64),
        center.1.clamp(0.0, size.1 as f64),
    )
}

/// Масштаб картинки `picture` в области `viewport_size`: заданный `zoom` или вписанный целиком в
/// пределах масштаба.
pub fn zoom_in(
    picture: &Picture,
    zoom: Option<ZoomState>,
    viewport_size: (usize, usize),
) -> ZoomState {
    let size = (picture.width, picture.height);

    zoom.unwrap_or(ZoomState {
        scale: pepe_ui::draw::parts::fit_zoom(size, viewport_size)
            .clamp(ZoomState::MIN, ZoomState::MAX),
        center: (size.0 as f64 / 2.0, size.1 as f64 / 2.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_the_point_under_the_pointer_in_place() {
        let start = ZoomState {
            scale: 1.0,
            center: (50.0, 50.0),
        };
        let (anchor, viewport_size, size) = ((80.0, 30.0), (100, 100), (100, 100));
        let zoom = zoomed(start, 2.0, anchor, viewport_size, size);
        let point_under_pointer = |zoom: ZoomState| {
            let scale = f64::from(zoom.scale);
            (
                zoom.center.0 + (anchor.0 - 50.0) / scale,
                zoom.center.1 + (anchor.1 - 50.0) / scale,
            )
        };
        assert_eq!(zoom.scale, 2.0);
        assert_eq!(point_under_pointer(zoom), point_under_pointer(start));
    }

    #[test]
    fn zoom_of_an_empty_room_stays_finite() {
        let start = ZoomState {
            scale: 0.0,
            center: (5.0, 5.0),
        };
        let zoom = zoomed(start, 2.0, (0.0, 0.0), (0, 0), (10, 10));
        assert!(
            zoom.scale >= ZoomState::MIN && zoom.center.0.is_finite() && zoom.center.1.is_finite()
        );
    }
}
