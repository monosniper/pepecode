//! Заголовок окна: имя проекта и кнопки окна. Рамку окна рисует сам редактор.

use super::{Canvas, Painter, blend, chrome::label, draw, line_height};
use crate::picture::Picture;

/// Высота заголовка и ширина кнопки окна.
const HEIGHT: f32 = 30.0;
const BUTTON: f32 = 46.0;
/// Сторона значка приложения в заголовке и отступ от него до названия.
const ICON: f32 = 20.0;
const ICON_GAP: f32 = 8.0;
/// Фон кнопки закрытия под указателем.
const CLOSE_HOVER: u32 = 0xc42b1c;

/// Кнопка окна в заголовке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Minimize,
    Maximize,
    Close,
}

const BUTTONS: [Button; 3] = [Button::Minimize, Button::Maximize, Button::Close];

pub fn title_height(scale: f32) -> usize {
    (HEIGHT * scale) as usize
}

/// Кнопка окна под точкой `x` заголовка шириной `width`.
pub fn title_button(x: f64, width: usize, scale: f32) -> Option<Button> {
    let size = f64::from(BUTTON * scale);
    let from_right = (width as f64 - x) / size;

    (0.0..3.0)
        .contains(&from_right)
        .then(|| BUTTONS[2 - from_right as usize])
}

impl Painter {
    /// Рисует заголовок: `text` посередине, кнопки окна справа; `hovered` - кнопка под
    /// указателем, `maximized` - окно развёрнуто.
    pub fn title(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        text: &str,
        hovered: Option<Button>,
        maximized: bool,
    ) {
        let theme = self.theme;
        let (width, height) = (canvas.area.width, canvas.area.height);
        canvas.fill(0.0, width as f32, 0, height, theme.chrome);
        let side = (ICON * scale).round() as usize;
        let stale = (self.favicon_scaled.as_ref()).is_none_or(|(size, _)| *size != side);
        if let Some(picture) = self.favicon.as_ref().filter(|_| stale) {
            self.favicon_scaled = Some((side, shrink(picture, side)));
        }
        let laid = label(&mut self.labels, &mut self.fonts, text, scale);
        // Значок и название стоят вместе посередине заголовка.
        let icon = (self.favicon_scaled.as_ref()).map_or(0.0, |_| side as f32 + ICON_GAP * scale);
        let start = ((width as f32 - icon - laid.width) / 2.0).max(0.0);
        if let Some((_, pixels)) = &self.favicon_scaled {
            let (left, top) = (start as usize, height.saturating_sub(side) / 2);
            for (y, source) in pixels.chunks_exact(side).enumerate() {
                let row = canvas.row(top + y);
                for (x, &pixel) in source.iter().enumerate() {
                    if let Some(target) = row.get_mut(left + x) {
                        *target = blend(*target, pixel & 0xff_ffff, pixel >> 24);
                    }
                }
            }
        }
        let (left, top) = (
            start + icon,
            (height as i32 - line_height(scale) as i32) / 2,
        );
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            left,
            top,
            theme.dim,
        );
        let size = BUTTON * scale;
        for (index, button) in BUTTONS.into_iter().enumerate() {
            let left = width as f32 - (3 - index) as f32 * size;
            let lit = hovered == Some(button);
            let color = match (lit, button) {
                (true, Button::Close) => {
                    canvas.fill(left, left + size, 0, height, CLOSE_HOVER);

                    0xffffff
                }
                (true, _) => {
                    canvas.fill(left, left + size, 0, height, theme.shown);

                    theme.text
                }
                (false, _) => theme.dim,
            };
            let (x, y) = (left + size / 2.0, height as f32 / 2.0);
            glyph(canvas, button, maximized, (x, y), scale, color);
        }
    }
}

/// Картинка, уменьшенная до квадрата `side`: каждый пиксель - среднее по своему участку
/// исходной картинки с учётом прозрачности. Пиксели 0xAARRGGBB.
fn shrink(picture: &Picture, side: usize) -> Vec<u32> {
    let mut pixels = Vec::with_capacity(side * side);
    for y in 0..side {
        let rows = y * picture.height / side
            ..((y + 1) * picture.height / side).max(y * picture.height / side + 1);
        for x in 0..side {
            let columns = x * picture.width / side
                ..((x + 1) * picture.width / side).max(x * picture.width / side + 1);
            let (mut sum, mut count) = ([0u64; 4], 0u64);
            for row in rows.clone() {
                for column in columns.clone() {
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

/// Значок кнопки окна с центром в `center`: черта, квадрат (два квадрата у развёрнутого окна)
/// или крест.
fn glyph(
    canvas: &mut Canvas,
    button: Button,
    maximized: bool,
    center: (f32, f32),
    scale: f32,
    color: u32,
) {
    let half = (5.0 * scale).round();
    let thick = scale.round().max(1.0);
    let (x, y) = center;
    let square = |canvas: &mut Canvas, left: f32, top: f32, side: f32| {
        let (top, side_px) = (top as i32, side as usize);
        canvas.fill(left, left + side, top, thick as usize, color);
        canvas.fill(
            left,
            left + side,
            top + side_px as i32 - thick as i32,
            thick as usize,
            color,
        );
        canvas.fill(left, left + thick, top, side_px, color);
        canvas.fill(left + side - thick, left + side, top, side_px, color);
    };
    match button {
        Button::Minimize => canvas.fill(x - half, x + half, y as i32, thick as usize, color),
        Button::Maximize if maximized => {
            let side = half * 1.6;
            let shift = half * 0.4;
            square(canvas, x - half + shift, y - half - shift, side);
            square(canvas, x - half, y - half + shift, side);
        }
        Button::Maximize => square(canvas, x - half, y - half, 2.0 * half),
        Button::Close => {
            // Две диагонали по пикселю.
            for step in 0..(2.0 * half) as i32 {
                let offset = step as f32 - half;
                for (px, py) in [(x + offset, y + offset), (x - offset - 1.0, y + offset)] {
                    canvas.fill(px, px + thick, py as i32, thick as usize, color);
                }
            }
        }
    }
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
        assert_eq!(shrink(&picture, 1), vec![0x7fff_ffff]);
    }

    #[test]
    fn buttons_stand_at_the_right_edge() {
        assert_eq!(title_button(999.0, 1000, 1.0), Some(Button::Close));
        assert_eq!(
            title_button(1000.0 - 47.0, 1000, 1.0),
            Some(Button::Maximize)
        );
        assert_eq!(
            title_button(1000.0 - 100.0, 1000, 1.0),
            Some(Button::Minimize)
        );
        assert_eq!(title_button(500.0, 1000, 1.0), None);
    }
}
