//! Масштаб и сдвиг картинки во вкладке и SVG в предпросмотре справа: колесо - зум вокруг
//! указателя, перетаскивание - сдвиг, кнопки; у картинки во вкладке - ещё клавиши `+`, `-`,
//! `0`.

use std::path::Path;

use crate::paint::{Target, Zoom, ZoomButton};
use crate::{app::App, viewers::preview::Preview};

/// Шаг кнопки.
const STEP: f32 = 1.25;
/// Во сколько раз меняет масштаб одна строка прокрутки колеса или тачпада.
const PER_LINE: f32 = 1.08;

/// Масштабируемая картинка показанной вкладки: размер, масштаб, область и её левый верхний
/// угол от угла редактора.
struct Spot {
    size: (usize, usize),
    zoom: Zoom,
    room: (usize, usize),
    origin: (f64, f64),
}

impl App {
    /// Картинка показанной вкладки и её размер.
    pub(crate) fn shown_picture(&self) -> Option<(&Path, (usize, usize))> {
        let path = self.shown_path()?;
        let picture = &self.picture_view(path)?.picture;

        Some((path, (picture.width, picture.height)))
    }

    /// Масштабируемая картинка: во вкладке - на всю область редактора, SVG - в предпросмотре.
    fn zoom_spot(&self) -> Option<Spot> {
        let path = self.shown_path()?;
        let layout = crate::editor::layout::layout(self.surface.as_ref()?.window(), self.split);
        if let Some(view) = self.picture_view(path) {
            let room = (layout.pane.width, layout.pane.height);
            return Some(Spot {
                size: (view.picture.width, view.picture.height),
                zoom: view.zoom_in(room),
                room,
                origin: (0.0, 0.0),
            });
        }
        let known = self.lang.known(path)?;
        let Some(Preview::Svg(svg)) = &known.preview else {
            return None;
        };
        let (picture, preview) = (svg.picture.as_ref()?, layout.preview);
        if preview.width == 0 {
            return None;
        }
        let room = (preview.width, preview.height);

        Some(Spot {
            size: (picture.width, picture.height),
            zoom: crate::viewers::zoom_in(picture, known.zoom, room),
            room,
            origin: (
                preview.left as f64 - layout.pane.left as f64,
                preview.top as f64 - layout.pane.top as f64,
            ),
        })
    }

    /// Заданный масштаб масштабируемой картинки для правки.
    fn zoom_slot(&mut self) -> Option<&mut Option<Zoom>> {
        let path = self.shown_path()?.to_owned();
        if self.picture_view(&path).is_some() {
            return (self.shown_view_mut()?.as_picture_mut()).map(|view| &mut view.zoom);
        }

        Some(&mut self.lang.known_mut(&path)?.zoom)
    }

    /// Масштаб масштабируемой картинки: заданный или вписанный целиком.
    pub(crate) fn picture_zoom(&self) -> Option<Zoom> {
        Some(self.zoom_spot()?.zoom)
    }

    /// Меняет масштаб в `factor` раз так, что точка `anchor` области остаётся на месте.
    pub(crate) fn zoom_by(&mut self, factor: f32, anchor: (f64, f64)) {
        let Some(spot) = self.zoom_spot() else {
            return;
        };
        if let Some(zoom) = self.zoom_slot() {
            *zoom = Some(zoomed(spot.zoom, factor, anchor, spot.room, spot.size));
        }
        self.redraw();
    }

    /// Середина области: кнопки и клавиши масштабируют вокруг неё.
    fn middle(&self) -> (f64, f64) {
        self.zoom_spot().map_or((0.0, 0.0), |spot| {
            (spot.room.0 as f64 / 2.0, spot.room.1 as f64 / 2.0)
        })
    }

    /// Кнопка процентов и `0`: вписанная картинка - в 100%, иначе - вписать.
    pub(crate) fn zoom_toggle(&mut self) {
        let Some(spot) = self.zoom_spot() else {
            return;
        };
        if let Some(zoom) = self.zoom_slot()
            && zoom.take().is_none()
        {
            let center = (spot.size.0 as f64 / 2.0, spot.size.1 as f64 / 2.0);
            *zoom = Some(Zoom { scale: 1.0, center });
        }
        self.redraw();
    }

    /// Кнопка "Вписать": картинка вписана целиком.
    fn zoom_fit(&mut self) {
        if let Some(zoom) = self.zoom_slot() {
            *zoom = None;
        }
        self.redraw();
    }

    /// Клавиша над картинкой во вкладке: `+` и `=` - крупнее, `-` - мельче, `0` - вписать или
    /// 100%. `true` - клавиша масштаба.
    pub(crate) fn zoom_key(&mut self, text: &str) -> bool {
        if self.shown_picture().is_none() {
            return false;
        }
        let middle = self.middle();
        match text {
            "+" | "=" => self.zoom_by(STEP, middle),
            "-" | "_" => self.zoom_by(1.0 / STEP, middle),
            "0" => self.zoom_toggle(),
            _ => return false,
        }

        true
    }

    /// Колесо или тачпад над картинкой: зум вокруг указателя. `false` - картинки нет.
    pub(crate) fn zoom_wheel(&mut self, lines: f64) -> bool {
        let Some(spot) = self.zoom_spot() else {
            return false;
        };
        let anchor = (
            self.mouse.at.x - spot.origin.0,
            self.mouse.at.y - spot.origin.1,
        );
        self.zoom_by(PER_LINE.powf(-lines as f32), anchor);

        true
    }

    /// Нажатие над картинкой: кнопка масштаба срабатывает, мимо кнопок - начинается сдвиг.
    /// `true` - нажатие досталось картинке.
    pub(crate) fn picture_press(&mut self) -> bool {
        let middle = self.middle();
        match self.mouse.hot {
            Target::Play => return self.play_shown(),
            Target::Zoom(ZoomButton::Out) => self.zoom_by(1.0 / STEP, middle),
            Target::Zoom(ZoomButton::Toggle) => self.zoom_toggle(),
            Target::Zoom(ZoomButton::In) => self.zoom_by(STEP, middle),
            Target::Zoom(ZoomButton::Fit) => self.zoom_fit(),
            Target::Picture => {
                self.mouse.panning = Some((self.mouse.at.x, self.mouse.at.y));
                self.aim();
            }
            _ => return false,
        }

        true
    }

    /// Указатель двинулся при зажатой кнопке над картинкой: картинка едет за ним.
    pub(crate) fn picture_pull(&mut self) {
        let Some(last) = self.mouse.panning else {
            return;
        };
        let Some(Spot { size, zoom, .. }) = self.zoom_spot() else {
            return;
        };
        let now = (self.mouse.at.x, self.mouse.at.y);
        self.mouse.panning = Some(now);
        let shift = f64::from(zoom.scale);
        let center = (
            zoom.center.0 - (now.0 - last.0) / shift,
            zoom.center.1 - (now.1 - last.1) / shift,
        );
        if let Some(slot) = self.zoom_slot() {
            *slot = Some(Zoom {
                center: clamp(center, size),
                ..zoom
            });
        }
        self.redraw();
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
