//! Декодированная картинка и её вписывание в область.

/// Декодированная картинка: пиксели 0xAARRGGBB по строкам. У анимации - ещё кадры целиком
/// и их длительность в миллисекундах; `pixels` - первый кадр, его место в `frames` пусто.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
    pub frames: Vec<(Vec<u32>, u32)>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_fits_the_room_without_growing() {
        assert_eq!(fit((100, 50), (400, 400)), (100, 50));
        assert_eq!(fit((800, 400), (400, 400)), (400, 200));
        assert_eq!(fit((400, 800), (400, 400)), (200, 400));
        assert_eq!(fit((10_000, 1), (100, 100)), (100, 1));
        assert_eq!(fit((5, 5), (0, 0)), (0, 1));
    }
}
