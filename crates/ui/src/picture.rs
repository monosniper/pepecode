//! Декодированная картинка и её вписывание в область.

/// Декодированная картинка: пиксели 0xAARRGGBB по строкам. У анимации - ещё кадры целиком
/// и их длительность в миллисекундах; `pixels` - первый кадр, его место в `frames` пусто.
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
    /// Кадр анимации на момент `elapsed` от её начала (по кругу) и сколько ему ещё стоять;
    /// `None` - картинка не анимирована.
    pub fn frame_at(&self, elapsed: std::time::Duration) -> Option<(usize, std::time::Duration)> {
        let total: u64 = self.frames.iter().map(|(_, delay)| u64::from(*delay)).sum();
        if self.frames.len() < 2 || total == 0 {
            return None;
        }
        let mut at = elapsed.as_millis() as u64 % total;
        for (index, (_, delay)) in self.frames.iter().enumerate() {
            let delay = u64::from(*delay);
            if at < delay {
                return Some((index, std::time::Duration::from_millis(delay - at)));
            }
            at -= delay;
        }

        Some((0, std::time::Duration::ZERO))
    }
}

/// Размер, в который картинка `width` x `height` вписывается в область `room`, не увеличиваясь.
pub(crate) fn fit((width, height): (usize, usize), room: (usize, usize)) -> (usize, usize) {
    if width <= room.0 && height <= room.1 {
        return (width, height);
    }
    // Сравнение сторон в целых: какая сторона упирается в область первой.
    if width * room.1 >= height * room.0 {
        (room.0, (height * room.0 / width).max(1))
    } else {
        ((width * room.1 / height).max(1), room.1)
    }
}

/// Наибольшее число проб по стороне участка при уменьшении: крупная картинка уменьшается
/// за время, не зависящее от её размера.
const SAMPLES: usize = 4;

/// Картинка, уменьшенная до `width` x `height`: каждый пиксель - среднее по своему участку
/// исходной картинки (не больше `SAMPLES` проб по стороне) с учётом прозрачности. Пиксели
/// 0xAARRGGBB.
pub(crate) fn shrink(picture: &Picture, (width, height): (usize, usize)) -> Vec<u32> {
    let span = |at: usize, of: usize, to: usize| {
        let range = at * of / to..((at + 1) * of / to).max(at * of / to + 1);
        let step = range.len().div_ceil(SAMPLES).max(1);
        range.step_by(step)
    };
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let (mut sum, mut count) = ([0u64; 4], 0u64);
            for row in span(y, picture.height, height) {
                for column in span(x, picture.width, width) {
                    let pixel = picture.pixels[row * picture.width + column];
                    let alpha = u64::from(pixel >> 24);
                    sum[0] += alpha;
                    for (channel, shift) in [(1, 16), (2, 8), (3, 0)] {
                        sum[channel] += u64::from((pixel >> shift) & 0xff) * alpha;
                    }
                    count += 1;
                }
            }
            let alpha = sum[0] / count.max(1);
            let channel = |index: usize| (sum[index] / sum[0].max(1)) as u32;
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
        // 2x2: два белых непрозрачных пикселя и два прозрачных.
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
