//! Окошко вопроса посреди редактора: заголовок, пояснение и кнопки.

use super::{Area, Canvas, Hover, Painter, blend, chrome::label, draw, line_height, text_height};

/// Строки окошка: отступ, заголовок, пояснение, отступ, кнопки, отступ.
const ROWS: usize = 6;
/// Поля по бокам и промежуток между кнопками, в ячейках.
const MARGIN: usize = 3;
const GAP: usize = 2;
/// Поля текста внутри кнопки, в ячейках.
const PAD: usize = 2;

/// Где стоит окошко и его кнопки.
struct Place {
    left: f32,
    top: i32,
    width: f32,
    /// Левый и правый край каждой кнопки.
    buttons: Vec<(f32, f32)>,
}

impl Painter {
    fn place(
        &mut self,
        scale: f32,
        title: &str,
        text: &str,
        buttons: &[&str],
        area: Area,
    ) -> Place {
        let cell = self.cell_width(scale);
        let chars = |text: &str| text.chars().count();
        let row: usize = buttons
            .iter()
            .map(|label| chars(label) + 2 * PAD)
            .sum::<usize>()
            + GAP * buttons.len().saturating_sub(1);
        let inner = chars(title).max(chars(text)).max(row);
        let width = (inner + 2 * MARGIN) as f32 * cell;
        let height = ROWS * line_height(scale);
        let left = ((area.width as f32 - width) / 2.0).max(0.0);
        let top = ((text_height(area.height, scale) as i32 - height as i32) / 3).max(0);
        // Кнопки прижаты к правому краю.
        let mut right = left + width - MARGIN as f32 * cell;
        let mut places: Vec<(f32, f32)> = buttons
            .iter()
            .rev()
            .map(|label| {
                let size = (chars(label) + 2 * PAD) as f32 * cell;
                let place = (right - size, right);
                right -= size + GAP as f32 * cell;

                place
            })
            .collect();
        places.reverse();

        Place {
            left,
            top,
            width,
            buttons: places,
        }
    }

    /// Кнопка окошка под точкой `point` редактора.
    pub fn question_button(
        &mut self,
        point: (f64, f64),
        scale: f32,
        (title, text, buttons): (&str, &str, &[&str]),
        area: Area,
    ) -> Option<usize> {
        let place = self.place(scale, title, text, buttons, area);
        let line = line_height(scale) as f64;
        let row = place.top as f64 + 4.0 * line;
        if point.1 < row || point.1 >= row + line {
            return None;
        }

        (place.buttons.iter())
            .position(|&(from, to)| point.0 >= f64::from(from) && point.0 < f64::from(to))
    }

    /// Рисует окошко: кнопка `focused` выбрана клавишами, под указателем - подсвечена.
    pub fn question(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (title, text, buttons): (&str, &str, &[&str]),
        focused: usize,
    ) {
        let theme = self.theme;
        let place = self.place(scale, title, text, buttons, canvas.area);
        let (line, cell) = (line_height(scale), self.cell_width(scale));
        let (left, top, right) = (place.left, place.top, place.left + place.width);
        // Рамка в пиксель и фон.
        canvas.fill(left - 1.0, right + 1.0, top - 1, ROWS * line + 2, theme.dim);
        canvas.fill(left, right, top, ROWS * line, theme.chrome);
        let x = left + MARGIN as f32 * cell;
        for (row, text, color) in [(1, title, theme.text), (2, text, theme.dim)] {
            let laid = label(&mut self.labels, &mut self.fonts, text, scale);
            let y = top + (row * line) as i32;
            draw(canvas, &mut self.fonts, &mut self.glyphs, laid, x, y, color);
        }
        let y = top + (4 * line) as i32;
        for (index, (&(from, to), name)) in place.buttons.iter().zip(buttons).enumerate() {
            let hovered = self.hover == Hover::Question(index);
            let fill = match (index == focused, hovered) {
                (true, _) => theme.selection,
                (false, true) => blend(theme.chrome, theme.selection, 160),
                (false, false) => theme.shown,
            };
            canvas.round((from, to), y, line, 4.0 * scale, fill);
            let laid = label(&mut self.labels, &mut self.fonts, *name, scale);
            let at = from + PAD as f32 * cell;
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                at,
                y,
                theme.text,
            );
        }
    }
}
