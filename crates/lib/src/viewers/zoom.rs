//! Масштаб и сдвиг картинки во вкладке и SVG в предпросмотре справа: колесо - зум вокруг
//! указателя, перетаскивание - сдвиг, кнопки; у картинки во вкладке - ещё клавиши `+`, `-`,
//! `0`.

use pepe_ui::{draw::parts::ZoomState, keys::KeyAction};

use crate::viewers::picture::Picture;

/// Шаг кнопки.
pub const ZOOM_STEP: f32 = 1.25;
/// Во сколько раз меняет масштаб одна строка прокрутки колеса или тачпада.
pub const PER_LINE: f32 = 1.08;

/// Масштабируемая картинка показанной вкладки: размер, заданный (`None` - вписана) и
/// действующий масштаб, область и её левый верхний угол от угла редактора.
pub struct PictureZoom {
    size: (usize, usize),
    chosen_zoom: Option<ZoomState>,
    pub zoom: ZoomState,
    room: (usize, usize),
    origin: (f64, f64),
}

/// Что делают с масштабом картинки клавиши, кнопки, колесо и перетаскивание.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoomOp {
    /// В `factor` раз вокруг точки `at` от угла редактора; `None` - вокруг середины области.
    By(f32, Option<(f64, f64)>),
    /// Вписанная - в 100%, иначе вписать.
    Toggle,
    Fit,
    /// Сдвиг перетаскиванием на столько пикселей окна.
    Pan((f64, f64)),
}

/// Масштаб картинки клавишей: `+` и `=` - крупнее, `-` - мельче, `0` - вписать или 100%.
pub fn zoom_key(act: KeyAction) -> Option<ZoomOp> {
    match act {
        KeyAction::ViewZoomIn => Some(ZoomOp::By(ZOOM_STEP, None)),
        KeyAction::ViewZoomOut => Some(ZoomOp::By(1.0 / ZOOM_STEP, None)),
        KeyAction::ViewZoomToggle => Some(ZoomOp::Toggle),
        _ => None,
    }
}

impl PictureZoom {
    /// Картинка `picture` с заданным масштабом `chosen_zoom` в области `room` с углом `origin`.
    pub fn new(
        picture: &Picture,
        chosen_zoom: Option<ZoomState>,
        room: (usize, usize),
        origin: (f64, f64),
    ) -> Self {
        Self {
            size: (picture.width, picture.height),
            chosen_zoom,
            zoom: zoom_in(picture, chosen_zoom, room),
            room,
            origin,
        }
    }

    /// Заданный масштаб после `op`; `None` - вписана целиком.
    pub fn apply(&self, op: ZoomOp) -> Option<ZoomState> {
        match op {
            ZoomOp::By(factor, at) => {
                let middle = (self.room.0 as f64 / 2.0, self.room.1 as f64 / 2.0);
                let anchor = at.map_or(middle, |at| (at.0 - self.origin.0, at.1 - self.origin.1));
                Some(zoomed(self.zoom, factor, anchor, self.room, self.size))
            }
            ZoomOp::Toggle => {
                let center = (self.size.0 as f64 / 2.0, self.size.1 as f64 / 2.0);
                self.chosen_zoom
                    .is_none()
                    .then_some(ZoomState { scale: 1.0, center })
            }
            ZoomOp::Fit => None,
            ZoomOp::Pan(shift) => {
                let scale = f64::from(self.zoom.scale);
                let (x, y) = self.zoom.center;
                let center = clamp((x - shift.0 / scale, y - shift.1 / scale), self.size);
                Some(ZoomState {
                    center,
                    ..self.zoom
                })
            }
        }
    }
}

/// Масштаб `zoom` картинки размером `size`, изменённый в `factor` раз так, что точка `anchor`
/// области размером `room` остаётся на месте.
fn zoomed(
    zoom: ZoomState,
    factor: f32,
    anchor: (f64, f64),
    room: (usize, usize),
    size: (usize, usize),
) -> ZoomState {
    let old = zoom.scale.clamp(ZoomState::MIN, ZoomState::MAX);
    let scale = (old * factor).clamp(ZoomState::MIN, ZoomState::MAX);
    let middle = (room.0 as f64 / 2.0, room.1 as f64 / 2.0);
    let (old, new) = (f64::from(old), f64::from(scale));
    let point = (
        zoom.center.0 + (anchor.0 - middle.0) / old,
        zoom.center.1 + (anchor.1 - middle.1) / old,
    );
    let center = (
        point.0 - (anchor.0 - middle.0) / new,
        point.1 - (anchor.1 - middle.1) / new,
    );

    ZoomState {
        scale,
        center: clamp(center, size),
    }
}

/// Середина области не уходит за края картинки размером `size`.
fn clamp(center: (f64, f64), size: (usize, usize)) -> (f64, f64) {
    (
        center.0.clamp(0.0, size.0 as f64),
        center.1.clamp(0.0, size.1 as f64),
    )
}

/// Масштаб картинки `picture` в области `room`: заданный `zoom` или вписанный целиком в
/// пределах масштаба.
pub fn zoom_in(picture: &Picture, zoom: Option<ZoomState>, room: (usize, usize)) -> ZoomState {
    let size = (picture.width, picture.height);

    zoom.unwrap_or(ZoomState {
        scale: pepe_ui::draw::parts::fit_zoom(size, room).clamp(ZoomState::MIN, ZoomState::MAX),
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
        let (anchor, room, size) = ((80.0, 30.0), (100, 100), (100, 100));
        let zoom = zoomed(start, 2.0, anchor, room, size);
        // Точка картинки под указателем: до и после.
        let under = |zoom: ZoomState| {
            let shift = f64::from(zoom.scale);
            (
                zoom.center.0 + (anchor.0 - 50.0) / shift,
                zoom.center.1 + (anchor.1 - 50.0) / shift,
            )
        };
        assert_eq!(zoom.scale, 2.0);
        assert_eq!(under(zoom), under(start));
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
