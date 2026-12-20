//! Масштаб и сдвиг картинки во вкладке и SVG в предпросмотре справа: колесо - зум вокруг
//! указателя, перетаскивание - сдвиг, кнопки; у картинки во вкладке - ещё клавиши `+`, `-`,
//! `0`.

use pepe_ui::{draw::base::Zoom, keys::Act};

use crate::viewers::picture::Picture;

/// Шаг кнопки.
pub const STEP: f32 = 1.25;
/// Во сколько раз меняет масштаб одна строка прокрутки колеса или тачпада.
pub const PER_LINE: f32 = 1.08;

/// Масштабируемая картинка показанной вкладки: размер, заданный (`None` - вписана) и
/// действующий масштаб, область и её левый верхний угол от угла редактора.
pub struct Spot {
    size: (usize, usize),
    set: Option<Zoom>,
    pub zoom: Zoom,
    room: (usize, usize),
    origin: (f64, f64),
}

/// Что делают с масштабом картинки клавиши, кнопки, колесо и протяжка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoomOp {
    /// В `factor` раз вокруг точки `at` от угла редактора; `None` - вокруг середины области.
    By(f32, Option<(f64, f64)>),
    /// Вписанная - в 100%, иначе вписать.
    Toggle,
    Fit,
    /// Сдвиг протяжкой на столько пикселей окна.
    Pan((f64, f64)),
}

/// Масштаб картинки клавишей: `+` и `=` - крупнее, `-` - мельче, `0` - вписать или 100%.
pub fn zoom_key(act: Act) -> Option<ZoomOp> {
    match act {
        Act::ViewZoomIn => Some(ZoomOp::By(STEP, None)),
        Act::ViewZoomOut => Some(ZoomOp::By(1.0 / STEP, None)),
        Act::ViewZoomToggle => Some(ZoomOp::Toggle),
        _ => None,
    }
}

impl Spot {
    /// Картинка `picture` с заданным масштабом `set` в области `room` с углом `origin`.
    pub fn new(
        picture: &Picture,
        set: Option<Zoom>,
        room: (usize, usize),
        origin: (f64, f64),
    ) -> Self {
        Self {
            size: (picture.width, picture.height),
            set,
            zoom: zoom_in(picture, set, room),
            room,
            origin,
        }
    }

    /// Заданный масштаб после `op`; `None` - вписана целиком.
    pub fn apply(&self, op: ZoomOp) -> Option<Zoom> {
        match op {
            ZoomOp::By(factor, at) => {
                let middle = (self.room.0 as f64 / 2.0, self.room.1 as f64 / 2.0);
                let anchor = at.map_or(middle, |at| (at.0 - self.origin.0, at.1 - self.origin.1));
                Some(zoomed(self.zoom, factor, anchor, self.room, self.size))
            }
            ZoomOp::Toggle => {
                let center = (self.size.0 as f64 / 2.0, self.size.1 as f64 / 2.0);
                self.set.is_none().then_some(Zoom { scale: 1.0, center })
            }
            ZoomOp::Fit => None,
            ZoomOp::Pan(shift) => {
                let scale = f64::from(self.zoom.scale);
                let (x, y) = self.zoom.center;
                let center = clamp((x - shift.0 / scale, y - shift.1 / scale), self.size);
                Some(Zoom {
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
    zoom: Zoom,
    factor: f32,
    anchor: (f64, f64),
    room: (usize, usize),
    size: (usize, usize),
) -> Zoom {
    let old = zoom.scale.clamp(Zoom::LEAST, Zoom::MOST);
    let scale = (old * factor).clamp(Zoom::LEAST, Zoom::MOST);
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

    Zoom {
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
pub fn zoom_in(picture: &Picture, zoom: Option<Zoom>, room: (usize, usize)) -> Zoom {
    let size = (picture.width, picture.height);

    zoom.unwrap_or(Zoom {
        scale: pepe_ui::draw::base::fit_zoom(size, room).clamp(Zoom::LEAST, Zoom::MOST),
        center: (size.0 as f64 / 2.0, size.1 as f64 / 2.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_the_point_under_the_pointer_in_place() {
        let start = Zoom {
            scale: 1.0,
            center: (50.0, 50.0),
        };
        let (anchor, room, size) = ((80.0, 30.0), (100, 100), (100, 100));
        let zoom = zoomed(start, 2.0, anchor, room, size);
        // Точка картинки под указателем: до и после.
        let under = |zoom: Zoom| {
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
        let start = Zoom {
            scale: 0.0,
            center: (5.0, 5.0),
        };
        let zoom = zoomed(start, 2.0, (0.0, 0.0), (0, 0), (10, 10));
        assert!(
            zoom.scale >= Zoom::LEAST && zoom.center.0.is_finite() && zoom.center.1.is_finite()
        );
    }
}
