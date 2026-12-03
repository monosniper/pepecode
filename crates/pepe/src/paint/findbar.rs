//! Окошко поиска по файлу в правом верхнем углу редактора, как в IDEA: строка ввода, счётчик
//! найденного и кнопки к предыдущему, следующему и закрытия.

use super::{Area, Canvas, Hover, Painter, blend, chrome::label, draw, line_height};

/// Ширина строки ввода в ячейках, ширина кнопки и отступ окошка от краёв.
const FIELD: f32 = 28.0;
const BUTTON: f32 = 3.0;
const COUNTER: f32 = 9.0;
const MARGIN: f32 = 1.0;
/// Справа место под полосу прокрутки.
const RIGHT: f32 = 3.0;

/// Кнопки окошка по порядку.
pub const BUTTONS: [&str; 3] = ["↑", "↓", "×"];

/// Где стоит окошко: левый край, верх, ширина, высота.
fn place(area: Area, cell: f32, line: usize) -> (f32, i32, f32, usize) {
    let width = (FIELD + COUNTER + BUTTON * BUTTONS.len() as f32 + 2.0 * MARGIN) * cell;
    let left = (area.width as f32 - width - RIGHT * cell).max(0.0);

    (left, (line / 3) as i32, width, line + line / 2)
}

impl Painter {
    /// Кнопка окошка под точкой `point` редактора: 0 - к предыдущему, 1 - к следующему,
    /// 2 - закрыть; `Some(None)` - в окошке, но не на кнопке; `None` - мимо окошка.
    pub fn findbar_at(
        &mut self,
        point: (f64, f64),
        scale: f32,
        area: Area,
    ) -> Option<Option<usize>> {
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let (left, top, width, height) = place(area, cell, line);
        let inside = point.0 >= f64::from(left)
            && point.0 < f64::from(left + width)
            && point.1 >= f64::from(top)
            && point.1 < f64::from(top) + height as f64;
        if !inside {
            return None;
        }
        let buttons = left + (MARGIN + FIELD + COUNTER) * cell;
        let column = (point.0 as f32 - buttons) / (BUTTON * cell);

        Some(
            (column >= 0.0)
                .then_some(column as usize)
                .filter(|&button| button < BUTTONS.len()),
        )
    }

    /// Символ строки ввода окошка под точкой `point`; `None` - мимо неё.
    pub fn findbar_input(
        &mut self,
        point: (f64, f64),
        scale: f32,
        area: Area,
        input: super::Input,
    ) -> Option<usize> {
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let (left, top, _, height) = place(area, cell, line);
        let field = (left + MARGIN * cell / 2.0, left + (MARGIN + FIELD) * cell);
        let inside = point.0 >= f64::from(field.0)
            && point.0 < f64::from(field.1)
            && point.1 >= f64::from(top)
            && point.1 < f64::from(top) + height as f64;

        inside.then(|| {
            super::input_at(
                input,
                point.0,
                left + MARGIN * cell,
                (FIELD - 1.0) as usize,
                cell,
            )
        })
    }

    /// Рисует окошко: набранное в поле `input` и `counter` ("3/17").
    pub fn findbar(&mut self, canvas: &mut Canvas, scale: f32, input: super::Input, counter: &str) {
        let theme = self.theme;
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let (left, top, width, height) = place(canvas.area, cell, line);
        let radius = 5.0 * scale;
        canvas.round(
            (left - 1.0, left + width + 1.0),
            top - 1,
            height + 2,
            radius + 1.0,
            theme.dim,
        );
        canvas.round((left, left + width), top, height, radius, theme.chrome);
        let y = top + (height - line) as i32 / 2;
        // Строка ввода: набранное, а если оно длиннее поля - его конец.
        let field = (left + MARGIN * cell / 2.0, left + (MARGIN + FIELD) * cell);
        canvas.round(field, y, line, 3.0 * scale, theme.background);
        let room = (FIELD - 1.0) as usize;
        self.input(canvas, scale, (left + MARGIN * cell, y), room, input);
        // Счётчик: красным, если ничего не найдено.
        let color = if counter == "0" {
            super::ERROR_COLOR
        } else {
            theme.dim
        };
        let laid = label(&mut self.labels, &mut self.fonts, counter, scale);
        let at = left + (MARGIN + FIELD + 0.5) * cell;
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            at,
            y,
            color,
        );
        let buttons = left + (MARGIN + FIELD + COUNTER) * cell;
        for (index, sign) in BUTTONS.iter().enumerate() {
            let from = buttons + index as f32 * BUTTON * cell;
            let lit = self.hover == Hover::Find(index);
            if lit {
                let fill = blend(theme.chrome, theme.selection, 200);
                canvas.round((from, from + BUTTON * cell), y, line, 3.0 * scale, fill);
            }
            let laid = label(&mut self.labels, &mut self.fonts, *sign, scale);
            let at = from + (BUTTON * cell - laid.width) / 2.0;
            let color = if lit { theme.text } else { theme.dim };
            draw(
                canvas,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                at,
                y,
                color,
            );
        }
    }
}
