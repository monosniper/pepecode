//! Протяжка модалки за шапку: окошко окна или вопрос о файле и экран настроек.

use std::time::Instant;

use winit::dpi::PhysicalPosition;

use crate::app::App;

/// Модалка, которую тянут за шапку.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ModalDrag {
    /// Окошко окна или вопрос о файле.
    Dialog,
    Setup,
}

/// Сдвиг `shift` модалки после шага указателя из `from` в `to`.
fn pulled(shift: (f32, f32), from: PhysicalPosition<f64>, to: PhysicalPosition<f64>) -> (f32, f32) {
    (
        shift.0 + (to.x - from.x) as f32,
        shift.1 + (to.y - from.y) as f32,
    )
}

impl App {
    /// Нажатие в шапке модалки `which`: начало протяжки; двойное возвращает её посреди окна.
    pub(crate) fn head_press(&mut self, which: ModalDrag) {
        if self.chrome.head_clicks.press(Instant::now(), which) > 1 {
            self.chrome.head_clicks.reset();
            *self.chrome.shift_of(which) = (0.0, 0.0);
            return self.redraw();
        }
        self.chrome.moving = Some((which, self.mouse.window()));
        self.update_cursor_icon();
    }

    /// Указатель перешёл в `to`: модалка, которую тянут, едет за ним.
    pub(crate) fn head_pull(&mut self, to: PhysicalPosition<f64>) {
        let Some((which, from)) = self.chrome.moving else {
            return;
        };
        self.chrome.moving = Some((which, to));
        let shift = self.chrome.shift_of(which);
        *shift = pulled(*shift, from, to);
        self.redraw();
    }
}

impl crate::chrome::Chrome {
    pub(crate) fn shift_of(&mut self, which: ModalDrag) -> &mut (f32, f32) {
        match which {
            ModalDrag::Dialog => &mut self.dialog_shift,
            ModalDrag::Setup => &mut self.setup.shift,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_drag_moves_the_modal_and_double_press_brings_it_back() {
        let (mut app, _events) = crate::app::tests::headless();
        let at = |x, y| PhysicalPosition::new(x, y);
        app.mouse.moved_to(at(100.0, 50.0));
        app.head_press(ModalDrag::Setup);
        app.head_pull(at(130.0, 40.0));
        app.head_pull(at(160.0, 45.0));
        assert_eq!(app.chrome.setup.shift, (60.0, -5.0));
        assert_eq!(app.chrome.dialog_shift, (0.0, 0.0));
        app.left_release();
        assert!(app.chrome.moving.is_none());
        // После отпускания указатель модалку не тянет.
        app.head_pull(at(400.0, 400.0));
        assert_eq!(app.chrome.setup.shift, (60.0, -5.0));
        app.head_press(ModalDrag::Setup);
        app.left_release();
        app.head_press(ModalDrag::Setup);
        assert_eq!(app.chrome.setup.shift, (0.0, 0.0));
    }
}
