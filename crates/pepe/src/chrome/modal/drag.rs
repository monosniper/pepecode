//! Протяжка модалки за шапку: окошко окна или вопрос о файле и экран настроек.

use winit::dpi::PhysicalPosition;

/// Модалка, которую тянут за шапку.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ModalDrag {
    /// Окошко окна или вопрос о файле.
    Dialog,
    Setup,
}

/// Сдвиг `shift` модалки после шага указателя из `from` в `to`.
pub(crate) fn pulled(
    shift: (f32, f32),
    from: PhysicalPosition<f64>,
    to: PhysicalPosition<f64>,
) -> (f32, f32) {
    (
        shift.0 + (to.x - from.x) as f32,
        shift.1 + (to.y - from.y) as f32,
    )
}

impl crate::chrome::Chrome {
    pub(in crate::chrome) fn shift_of(&mut self, which: ModalDrag) -> &mut (f32, f32) {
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
        app.parts.mouse.moved_to(at(100.0, 50.0));
        app.head_press(ModalDrag::Setup);
        app.head_pull(at(130.0, 40.0));
        app.head_pull(at(160.0, 45.0));
        assert_eq!(app.parts.chrome.setup.shift, (60.0, -5.0));
        assert_eq!(app.parts.chrome.dialog_shift, (0.0, 0.0));
        app.left_release();
        assert!(app.parts.chrome.moving.is_none());
        // После отпускания указатель модалку не тянет.
        app.head_pull(at(400.0, 400.0));
        assert_eq!(app.parts.chrome.setup.shift, (60.0, -5.0));
        app.head_press(ModalDrag::Setup);
        app.left_release();
        app.head_press(ModalDrag::Setup);
        assert_eq!(app.parts.chrome.setup.shift, (0.0, 0.0));
    }
}
