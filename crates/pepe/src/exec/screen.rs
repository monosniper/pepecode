//! Экран в памяти: показывает кадры исполнителя, как окно на Wayland, - по частям и в два буфера по
//! очереди. Сверяет каждый кадр с нарисованным целиком, если об этом просили.

use pepe_ui::draw::PixelRect;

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
    whole: Vec<u32>,
}

/// Меняет длину, как `softbuffer`: точки остаются на своих номерах.
fn resize(pixels: &mut Vec<u32>, length: usize) {
    if pixels.len() != length {
        let old_pixels = std::mem::replace(pixels, vec![0; length]);
        let kept = old_pixels.len().min(length);
        pixels[..kept].copy_from_slice(&old_pixels[..kept]);
    }
}

impl Screen {
    /// Экран, который паникует на кадре, отличном от нарисованного целиком хоть одной точкой.
    pub fn checked() -> Self {
        Screen {
            check: Some(Check::default()),
            ..Screen::default()
        }
    }

    /// Показанный буфер и картинка у композитора.
    #[cfg(test)]
    pub fn shown(&self) -> [&[u32]; 2] {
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
            whole,
        }) = &mut self.check
        else {
            return;
        };
        resize(composed, length);
        resize(whole, length);
        for part in &damage {
            for y in part.top..part.bottom() {
                let row = y * size.0 + part.left..y * size.0 + part.right();
                composed[row.clone()].copy_from_slice(&self.front.pixels[row]);
            }
        }
        *last_damage = damage;
        exec.raster(whole, size);
        if let Some(corners) = difference(&self.front.pixels, whole, size.0) {
            panic!("буфер отличается от целого кадра: углы отличий {corners:?}");
        }
        if let Some(corners) = difference(composed, whole, size.0) {
            panic!("композитор показывает не целый кадр: углы отличий {corners:?}");
        }
    }
}

/// Левый верхний и правый нижний углы прямоугольника, в котором точки `shown` не равны `whole`.
fn difference(
    shown: &[u32],
    whole: &[u32],
    width: usize,
) -> Option<((usize, usize), (usize, usize))> {
    if shown == whole {
        return None;
    }
    let wrong_places = (shown.iter().zip(whole).enumerate())
        .filter(|(_, (shown, whole))| shown != whole)
        .map(|(index, _)| (index % width, index / width));

    wrong_places.fold(None, |corners, (x, y)| {
        let (from, to) = corners.unwrap_or(((x, y), (x, y)));

        Some(((from.0.min(x), from.1.min(y)), (to.0.max(x), to.1.max(y))))
    })
}
