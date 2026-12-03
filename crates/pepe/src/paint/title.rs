//! Заголовок окна: имя проекта и кнопки окна. Рамку окна рисует сам редактор.

use super::{Canvas, Painter, chrome::label, draw, line_height};

/// Высота заголовка и ширина кнопки окна.
const HEIGHT: f32 = 30.0;
const BUTTON: f32 = 46.0;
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
        let laid = label(&mut self.labels, &mut self.fonts, text, scale);
        let left = ((width as f32 - laid.width) / 2.0).max(0.0);
        let top = (height as i32 - line_height(scale) as i32) / 2;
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
