//! Протяжка экрана настроек за шапку.

use std::time::Instant;

use crate::app::Cx;
use crate::chrome::setup::Setup;
use crate::paint;

impl Setup {
    /// Нажата шапка экрана настроек к `now` в точке окна `at`: начинается протяжка; второе
    /// нажатие подряд (`true`) возвращает экран посреди окна.
    pub(super) fn head_press(&mut self, now: Instant, at: (f64, f64)) -> bool {
        let again = self.head_clicks.press(now, ()) > 1;
        if again {
            self.head_clicks.reset();
            self.dialog.shift = (0.0, 0.0);
        } else {
            self.moving = Some(at);
        }

        again
    }

    /// Указатель перешёл в `to` при протяжке экрана настроек: экран едет за ним в пределах окна;
    /// `false` - его не тянут.
    pub(super) fn head_pull(&mut self, to: (f64, f64), cx: &Cx) -> bool {
        let Some(from) = self.moving.replace(to) else {
            return false;
        };
        let shift = self.dialog.shift;
        let shift = (
            shift.0 + (to.0 - from.0) as f32,
            shift.1 + (to.1 - from.1) as f32,
        );
        let window = (cx.screen.width as usize, cx.screen.height as usize);
        self.dialog.shift = paint::form_shift(window, cx.geometry.scale as f32, shift);

        true
    }
}
