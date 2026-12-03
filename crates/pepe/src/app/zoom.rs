//! Масштаб и сдвиг картинки во вкладке: колесо - зум вокруг указателя, перетаскивание -
//! сдвиг, кнопки и клавиши `+`, `-`, `0`.

use super::App;
use crate::paint::{self, Zoom, fit_zoom};

/// Пределы масштаба и шаг кнопки.
const LEAST: f32 = 0.02;
const MOST: f32 = 32.0;
const STEP: f32 = 1.25;
/// Во сколько раз меняет масштаб одна строка прокрутки колеса или тачпада.
const PER_LINE: f32 = 1.08;

impl App {
    /// Картинка показанной вкладки и её размер.
    fn shown_picture(&self) -> Option<(std::path::PathBuf, (usize, usize))> {
        let path = self.tabs.get(self.active)?.buffer().path();
        let picture = &self.picture_view(path)?.picture;

        Some((path.to_owned(), (picture.width, picture.height)))
    }

    /// Область картинки: ширина и высота текста области редактора, и масштаб интерфейса.
    fn picture_room(&self) -> Option<((usize, usize), f32)> {
        let window = self.surface.as_ref()?.window();
        let (area, scale) = (
            super::pane(window, self.split),
            super::scale(window, self.split),
        );

        Some(((area.width, paint::text_height(area.height, scale)), scale))
    }

    /// Масштаб показанной картинки: заданный или вписанный целиком.
    pub(super) fn picture_zoom(&self) -> Option<Zoom> {
        let (path, size) = self.shown_picture()?;
        let (room, _) = self.picture_room()?;

        Some(
            self.picture_view(&path)
                .and_then(|view| view.zoom)
                .unwrap_or(Zoom {
                    scale: fit_zoom(size, room),
                    center: (size.0 as f64 / 2.0, size.1 as f64 / 2.0),
                }),
        )
    }

    /// Меняет масштаб в `factor` раз так, что точка `anchor` области остаётся на месте.
    pub(super) fn zoom_by(&mut self, factor: f32, anchor: (f64, f64)) {
        let (Some((path, size)), Some(zoom), Some((room, _))) = (
            self.shown_picture(),
            self.picture_zoom(),
            self.picture_room(),
        ) else {
            return;
        };
        let scale = (zoom.scale * factor).clamp(LEAST, MOST);
        let middle = (room.0 as f64 / 2.0, room.1 as f64 / 2.0);
        let (old, new) = (f64::from(zoom.scale), f64::from(scale));
        let point = (
            zoom.center.0 + (anchor.0 - middle.0) / old,
            zoom.center.1 + (anchor.1 - middle.1) / old,
        );
        let center = (
            point.0 - (anchor.0 - middle.0) / new,
            point.1 - (anchor.1 - middle.1) / new,
        );
        if let Some(view) = self.picture_view_mut(&path) {
            view.zoom = Some(Zoom {
                scale,
                center: clamp(center, size),
            });
        }
        self.redraw();
    }

    /// Середина области: кнопки и клавиши масштабируют вокруг неё.
    fn middle(&self) -> (f64, f64) {
        self.picture_room().map_or((0.0, 0.0), |(room, _)| {
            (room.0 as f64 / 2.0, room.1 as f64 / 2.0)
        })
    }

    /// Кнопка процентов и `0`: вписанная картинка - в 100%, иначе - вписать.
    pub(super) fn zoom_toggle(&mut self) {
        let Some((path, size)) = self.shown_picture() else {
            return;
        };
        if let Some(view) = self.picture_view_mut(&path)
            && view.zoom.take().is_none()
        {
            let center = (size.0 as f64 / 2.0, size.1 as f64 / 2.0);
            view.zoom = Some(Zoom { scale: 1.0, center });
        }
        self.redraw();
    }

    /// Клавиша над картинкой: `+` и `=` - крупнее, `-` - мельче, `0` - вписать или 100%.
    /// `true` - клавиша масштаба.
    pub(super) fn zoom_key(&mut self, text: &str) -> bool {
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
    pub(super) fn zoom_wheel(&mut self, lines: f64) -> bool {
        if self.shown_picture().is_none() {
            return false;
        }
        let anchor = (self.mouse.at.x, self.mouse.at.y);
        self.zoom_by(PER_LINE.powf(-lines as f32), anchor);

        true
    }

    /// Кнопка масштаба под указателем.
    pub(super) fn zoom_button_under(&mut self) -> Option<usize> {
        self.shown_picture()?;
        let (room, scale) = self.picture_room()?;
        if !self.pane_free() {
            return None;
        }
        let point = (self.mouse.at.x, self.mouse.at.y);

        self.painter.zoom_button(point, scale, room)
    }

    /// Указатель над картинкой, мимо кнопок: её можно тянуть.
    pub(super) fn over_picture(&mut self) -> bool {
        let Some((room, _)) = self.picture_room() else {
            return false;
        };
        let inside = self.mouse.at.y >= 0.0 && self.mouse.at.y < room.1 as f64;

        self.shown_picture().is_some()
            && self.pane_free()
            && inside
            && self.zoom_button_under().is_none()
            && !self.play_under()
    }

    /// Указатель на кнопке проигрывания показанного видео.
    pub(super) fn play_under(&mut self) -> bool {
        let Some((path, _)) = self.shown_picture() else {
            return false;
        };
        let Some((room, scale)) = self.picture_room() else {
            return false;
        };
        let point = (self.mouse.at.x, self.mouse.at.y);

        self.picture_view(&path)
            .is_some_and(|view| view.video.is_some())
            && self.pane_free()
            && self.painter.play_at(point, scale, room)
    }

    /// Нажатие над картинкой: кнопка масштаба срабатывает, мимо кнопок - начинается сдвиг.
    /// `true` - нажатие досталось картинке.
    pub(super) fn picture_press(&mut self) -> bool {
        // Кнопка проигрывания видео открывает его системным плеером.
        if self.play_under() {
            if let Some((path, _)) = self.shown_picture()
                && let Err(error) = crate::video::play(&path)
            {
                self.say(error);
            }
            return true;
        }
        let middle = self.middle();
        match self.zoom_button_under() {
            Some(0) => self.zoom_by(1.0 / STEP, middle),
            Some(1) => self.zoom_toggle(),
            Some(_) => self.zoom_by(STEP, middle),
            None if self.over_picture() => {
                self.mouse.panning = Some((self.mouse.at.x, self.mouse.at.y));
                self.aim();
            }
            None => return false,
        }

        true
    }

    /// Указатель двинулся при зажатой кнопке над картинкой: картинка едет за ним.
    pub(super) fn picture_pull(&mut self) {
        let Some(last) = self.mouse.panning else {
            return;
        };
        let (Some((path, size)), Some(zoom)) = (self.shown_picture(), self.picture_zoom()) else {
            return;
        };
        let now = (self.mouse.at.x, self.mouse.at.y);
        self.mouse.panning = Some(now);
        let shift = f64::from(zoom.scale);
        let center = (
            zoom.center.0 - (now.0 - last.0) / shift,
            zoom.center.1 - (now.1 - last.1) / shift,
        );
        if let Some(view) = self.picture_view_mut(&path) {
            view.zoom = Some(Zoom {
                center: clamp(center, size),
                ..zoom
            });
        }
        self.redraw();
    }
}

/// Середина области не уходит за края картинки размером `size`.
fn clamp(center: (f64, f64), size: (usize, usize)) -> (f64, f64) {
    (
        center.0.clamp(0.0, size.0 as f64),
        center.1.clamp(0.0, size.1 as f64),
    )
}
