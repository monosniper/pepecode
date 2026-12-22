//! Декодированная картинка: кадры анимации, вписывание в область и уменьшение.

/// Декодированная картинка: пиксели 0xAARRGGBB по строкам. У анимации в `frames` лежат кадры
/// целиком и их длительность в миллисекундах. Первый кадр хранится в `pixels`, поэтому в `frames`
/// на его месте пусто.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
    pub frames: Vec<(Vec<u32>, u32)>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Picture")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("frames", &self.frames.len())
            .finish_non_exhaustive()
    }
}

impl Picture {
    /// Какой кадр анимации показывать через `elapsed` после её начала (анимация повторяется) и
    /// сколько он ещё простоит. `None` - картинка не анимирована.
    pub fn frame_at(&self, elapsed: std::time::Duration) -> Option<(usize, std::time::Duration)> {
        let total_ms: u64 = self.frames.iter().map(|(_, delay)| u64::from(*delay)).sum();
        if self.frames.len() < 2 || total_ms == 0 {
            return None;
        }
        let mut remaining_ms = elapsed.as_millis() as u64 % total_ms;
        for (index, (_, delay)) in self.frames.iter().enumerate() {
            let delay = u64::from(*delay);
            if remaining_ms < delay {
                return Some((
                    index,
                    std::time::Duration::from_millis(delay - remaining_ms),
                ));
            }
            remaining_ms -= delay;
        }

        Some((0, std::time::Duration::ZERO))
    }
}

/// Размер, при котором картинка `width` x `height` помещается в область `area`. Маленькая картинка
/// не увеличивается.
pub(crate) fn fit((width, height): (usize, usize), area: (usize, usize)) -> (usize, usize) {
    if width <= area.0 && height <= area.1 {
        return (width, height);
    }
    // Стороны сравниваются в целых числах: так видно, какая упирается в край области первой.
    if width * area.1 >= height * area.0 {
        (area.0, (height * area.0 / width).max(1))
    } else {
        ((width * area.1 / height).max(1), area.1)
    }
}

/// Сколько точек исходной картинки по стороне участка берётся самое большее. Из-за этого предела
/// время уменьшения не зависит от размера картинки.
const MAX_SAMPLES: usize = 4;

/// Уменьшает картинку до `width` x `height`. Каждый пиксель - среднее по своему участку исходной
/// картинки (не больше `MAX_SAMPLES` точек по стороне) с учётом прозрачности. Пиксели - 0xAARRGGBB.
pub fn shrink(picture: &Picture, (width, height): (usize, usize)) -> Vec<u32> {
    let sampled_range = |index: usize, source_size: usize, size: usize| {
        let range = index * source_size / size
            ..((index + 1) * source_size / size).max(index * source_size / size + 1);
        let step = range.len().div_ceil(MAX_SAMPLES).max(1);
        range.step_by(step)
    };
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let (mut sums, mut sample_count) = ([0u64; 4], 0u64);
            for row in sampled_range(y, picture.height, height) {
                for column in sampled_range(x, picture.width, width) {
                    let pixel = picture.pixels[row * picture.width + column];
                    let alpha = u64::from(pixel >> 24);
                    sums[0] += alpha;
                    for (channel, shift) in [(1, 16), (2, 8), (3, 0)] {
                        sums[channel] += u64::from((pixel >> shift) & 0xff) * alpha;
                    }
                    sample_count += 1;
                }
            }
            let alpha = sums[0] / sample_count.max(1);
            let channel = |index: usize| (sums[index] / sums[0].max(1)) as u32;
            pixels.push((alpha as u32) << 24 | channel(1) << 16 | channel(2) << 8 | channel(3));
        }
    }

    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinking_averages_and_keeps_transparency() {
        // Картинка 2x2: два белых непрозрачных пикселя и два прозрачных.
        let picture = Picture {
            width: 2,
            height: 2,
            pixels: vec![0xffff_ffff, 0, 0, 0xffff_ffff],
            frames: Vec::new(),
        };
        assert_eq!(shrink(&picture, (1, 1)), vec![0x7fff_ffff]);
        // В каждой колонке один белый и один прозрачный пиксель.
        assert_eq!(shrink(&picture, (2, 1)), vec![0x7fff_ffff; 2]);
    }

    #[test]
    fn picture_fits_the_room_without_growing() {
        assert_eq!(fit((100, 50), (400, 400)), (100, 50));
        assert_eq!(fit((800, 400), (400, 400)), (400, 200));
        assert_eq!(fit((400, 800), (400, 400)), (200, 400));
        assert_eq!(fit((10_000, 1), (100, 100)), (100, 1));
        assert_eq!(fit((5, 5), (0, 0)), (0, 1));
    }
}
