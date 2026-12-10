//! Масштаб и сдвиг картинки во вкладке и SVG в предпросмотре справа: колесо - зум вокруг
//! указателя, перетаскивание - сдвиг, кнопки; у картинки во вкладке - ещё клавиши `+`, `-`,
//! `0`.

use crate::paint::Zoom;

/// Шаг кнопки.
pub(crate) const STEP: f32 = 1.25;
/// Во сколько раз меняет масштаб одна строка прокрутки колеса или тачпада.
pub(crate) const PER_LINE: f32 = 1.08;

/// Масштабируемая картинка показанной вкладки: размер, масштаб, область и её левый верхний
/// угол от угла редактора.
pub(crate) struct Spot {
    pub(crate) size: (usize, usize),
    pub(crate) zoom: Zoom,
    pub(crate) room: (usize, usize),
    pub(crate) origin: (f64, f64),
}

/// Масштаб `zoom` картинки размером `size`, изменённый в `factor` раз так, что точка `anchor`
/// области размером `room` остаётся на месте.
pub(crate) fn zoomed(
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
pub(crate) fn clamp(center: (f64, f64), size: (usize, usize)) -> (f64, f64) {
    (
        center.0.clamp(0.0, size.0 as f64),
        center.1.clamp(0.0, size.1 as f64),
    )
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
