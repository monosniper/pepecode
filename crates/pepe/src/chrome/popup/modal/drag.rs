//! Протяжка модалки за шапку: сдвиг после шага указателя.

use winit::dpi::PhysicalPosition;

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
