//! Команды обвязки окна: протяжка экрана настроек, место, открывшее открытое.

use std::time::Instant;

use winit::dpi::PhysicalPosition;

use crate::chrome::{
    popup::modal::drag::pulled,
    setup::Setup,
    setup::toggle_buttons::{OpenOverlay, Source},
};

impl Setup {
    /// Экран настроек.
    pub(crate) fn dialog(&self) -> &crate::chrome::setup::settings_dialog::Dialog {
        &self.dialog
    }

    /// Место, открывшее открытое; `None` - забыть.
    pub(crate) fn put_opener(&mut self, opener: Option<(Source, OpenOverlay)>) {
        self.opener = opener;
    }

    /// Нажата шапка экрана настроек к `now` в точке окна `at`: начинается протяжка; второе
    /// нажатие подряд (`true`) возвращает экран посреди окна.
    pub(crate) fn head_press(&mut self, now: Instant, at: PhysicalPosition<f64>) -> bool {
        let again = self.head_clicks.press(now, ()) > 1;
        if again {
            self.head_clicks.reset();
            self.dialog.shift = (0.0, 0.0);
        } else {
            self.moving = Some(at);
        }

        again
    }

    /// Указатель перешёл в `to` при протяжке экрана настроек: экран едет за ним; `false` - его
    /// не тянут.
    pub(crate) fn head_pull(&mut self, to: PhysicalPosition<f64>) -> bool {
        let Some(from) = self.moving.replace(to) else {
            return false;
        };
        self.dialog.shift = pulled(self.dialog.shift, from, to);

        true
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use winit::dpi::PhysicalPosition;

    use crate::chrome::setup::Setup;

    #[test]
    fn head_drag_moves_the_setup_and_double_press_brings_it_back() {
        let mut setup = Setup::new();
        let at = |x, y| PhysicalPosition::new(x, y);
        let now = Instant::now();
        setup.head_press(now, at(100.0, 50.0));
        setup.head_pull(at(130.0, 40.0));
        setup.head_pull(at(160.0, 45.0));
        assert_eq!(setup.dialog.shift, (60.0, -5.0));
        assert!(setup.stop_moving() && !setup.moving());
        // После отпускания указатель модалку не тянет.
        assert!(!setup.head_pull(at(400.0, 400.0)));
        assert_eq!(setup.dialog.shift, (60.0, -5.0));
        let later = now + Duration::from_secs(5);
        setup.head_press(later, at(100.0, 50.0));
        setup.stop_moving();
        assert!(setup.head_press(later, at(100.0, 50.0)));
        assert_eq!(setup.dialog.shift, (0.0, 0.0));
    }
}
