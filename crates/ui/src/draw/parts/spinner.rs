//! Кольцо хода на месте значка: работа идёт, а сколько её осталось, неизвестно.

use crate::draw::{DrawList, Item, Scale, Size};

/// Сколько кадров в одном обороте.
pub const SPINNER_FRAMES: u32 = 12;
/// Радиус до середины черты и её толщина при масштабе 1, доля оборота, которую занимает дуга.
const RADIUS: f32 = 6.0;
const THICKNESS: f32 = 2.5;
const SWEEP: f32 = 0.25;

/// Рисует кольцо на месте значка 16 с левым краем `left`, посередине полосы с верхом `top` и высотой
/// `height`. `frame` - номер кадра вращения, цвета - дорожки и дуги.
pub fn spinner(
    out: &mut DrawList,
    (left, top, height): (f32, i32, usize),
    frame: u32,
    (track_color, color): (u32, u32),
    scale: Scale,
) {
    let center = (
        left + scale.icon(Size::S16) / 2.0,
        top as f32 + height as f32 / 2.0,
    );
    let from = (frame % SPINNER_FRAMES) as f32 / SPINNER_FRAMES as f32;
    for (from, sweep, color) in [(0.0, 1.0, track_color), (from, SWEEP, color)] {
        out.push(Item::Ring {
            center,
            radius: RADIUS * scale.ui,
            thick: THICKNESS * scale.ui,
            from,
            sweep,
            color,
        });
    }
}
