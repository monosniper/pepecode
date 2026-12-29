//! Экран в памяти: показывает кадры исполнителя, как окно на Wayland, - по частям и в два буфера по
//! очереди. Если об этом просили, сверяет каждый кадр с нарисованным целиком и проверяет, что надписи
//! помещаются в свои области и не лежат друг на друге.

use pepe_ui::draw::{PixelRect, label_check::check_labels};

use super::Exec;

/// Буфер окна.
#[derive(Default)]
struct Buffer {
    pixels: Vec<u32>,
    /// Сколько кадров назад показан; ноль - ни разу. Смена размера окна его не сбрасывает, как у
    /// `softbuffer`.
    age: usize,
}

#[derive(Default)]
pub struct Screen {
    back: Buffer,
    front: Buffer,
    /// `None` - кадры не сверяются.
    check: Option<Check>,
}

/// С чем сверяется показанное.
#[derive(Default)]
struct Check {
    /// Картинка у композитора: из буфера он берёт только повреждённое.
    composed: Vec<u32>,
    /// Что названо композитору в последнем кадре.
    damage: Vec<PixelRect>,
    /// Кадр, нарисованный целиком.
    full_frame: Vec<u32>,
}

/// Меняет длину, как `softbuffer`: точки остаются на своих номерах.
fn resize(pixels: &mut Vec<u32>, length: usize) {
    if pixels.len() != length {
        let old_pixels = std::mem::replace(pixels, vec![0; length]);
        let common_length = old_pixels.len().min(length);
        pixels[..common_length].copy_from_slice(&old_pixels[..common_length]);
    }
}

impl Screen {
    /// Экран, который паникует на кадре, отличном от нарисованного целиком хоть одной точкой, и на
    /// кадре с надписью не на своём месте.
    pub fn checked() -> Self {
        Screen {
            check: Some(Check::default()),
            ..Screen::default()
        }
    }

    /// Показанный буфер и картинка у композитора.
    #[cfg(test)]
    pub fn shown_frames(&self) -> [&[u32]; 2] {
        let composed = (self.check.as_ref()).map_or(&[][..], |check| &check.composed);

        [&self.front.pixels, composed]
    }

    /// Что названо композитору в последнем кадре.
    #[cfg(test)]
    pub fn damage(&self) -> &[PixelRect] {
        (self.check.as_ref()).map_or(&[], |check| &check.damage)
    }

    /// Показывает нынешний кадр в окне размера `size`.
    pub fn show(&mut self, exec: &mut Exec, size: (usize, usize)) {
        let length = size.0 * size.1;
        resize(&mut self.back.pixels, length);
        let damage = exec.redraw(&mut self.back.pixels, size, self.back.age);
        self.back.age = 1;
        if self.front.age > 0 {
            self.front.age += 1;
        }
        std::mem::swap(&mut self.back, &mut self.front);

        let Some(Check {
            composed,
            damage: last_damage,
            full_frame,
        }) = &mut self.check
        else {
            return;
        };
        resize(composed, length);
        resize(full_frame, length);
        for part in &damage {
            for y in part.top..part.bottom() {
                let row = y * size.0 + part.left..y * size.0 + part.right();
                composed[row.clone()].copy_from_slice(&self.front.pixels[row]);
            }
        }
        *last_damage = damage;
        let faults = check_labels(exec.frame(), size);
        assert!(faults.is_empty(), "надписи кадра: {faults:#?}");
        exec.raster(full_frame, size);
        if let Some(corners) = difference(&self.front.pixels, full_frame, size.0) {
            panic!("буфер отличается от целого кадра: углы отличий {corners:?}");
        }
        if let Some(corners) = difference(composed, full_frame, size.0) {
            panic!("композитор показывает не целый кадр: углы отличий {corners:?}");
        }
    }
}

/// Левый верхний и правый нижний углы прямоугольника, в котором точки `shown_frame` не равны
/// `full_frame`.
fn difference(
    shown_frame: &[u32],
    full_frame: &[u32],
    width: usize,
) -> Option<((usize, usize), (usize, usize))> {
    if shown_frame == full_frame {
        return None;
    }
    let wrong_places = (shown_frame.iter().zip(full_frame).enumerate())
        .filter(|(_, (shown_pixel, full_pixel))| shown_pixel != full_pixel)
        .map(|(index, _)| (index % width, index / width));

    wrong_places.fold(None, |corners, (x, y)| {
        let (from, to) = corners.unwrap_or(((x, y), (x, y)));

        Some(((from.0.min(x), from.1.min(y)), (to.0.max(x), to.1.max(y))))
    })
}
