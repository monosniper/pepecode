//! Окошко поиска по файлу в правом верхнем углу редактора, как в IDEA: строка ввода, счётчик
//! найденного и кнопки к предыдущему, следующему и закрытия.

use super::{Area, Canvas, Hover, Painter, Rect, blend, line_height};

/// Ширина строки ввода в ячейках, ширина кнопки и отступ окошка от краёв.
const FIELD: f32 = 28.0;
const BUTTON: f32 = 3.0;
const COUNTER: f32 = 9.0;
const MARGIN: f32 = 1.0;
/// Справа место под полосу прокрутки.
const RIGHT: f32 = 3.0;

/// Кнопки окошка по порядку.
pub const BUTTONS: [&str; 3] = ["↑", "↓", "×"];

/// Где стоит окошко.
fn place(area: Area, cell: f32, line: usize) -> Rect {
    let width = (FIELD + COUNTER + BUTTON * BUTTONS.len() as f32 + 2.0 * MARGIN) * cell;
    let left = (area.width as f32 - width - RIGHT * cell).max(0.0);

    Rect {
        left,
        top: (line / 3) as i32,
        width,
        height: line + line / 2,
    }
}

/// Строка ввода окошка `frame`.
fn field(frame: Rect, cell: f32) -> Rect {
    let left = frame.left + MARGIN * cell / 2.0;

    Rect {
        left,
        width: frame.left + (MARGIN + FIELD) * cell - left,
        ..frame
    }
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
        let frame = place(area, cell, line);
        if !frame.contains(point) {
            return None;
        }
        let buttons = frame.left + (MARGIN + FIELD + COUNTER) * cell;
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
        let frame = place(area, cell, line);
        let left = frame.left + MARGIN * cell;

        (field(frame, cell).contains(point))
            .then(|| super::input_at(input, point.0, left, (FIELD - 1.0) as usize, cell))
    }

    /// Рисует окошко: набранное в поле `input` и счётчик `counter`: номер выделенного
    /// вхождения от нуля, если оно выделено, и число вхождений ("3/17").
    pub fn findbar(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        input: super::Input,
        counter: Option<(Option<usize>, usize)>,
    ) {
        let theme = self.theme;
        let (cell, line) = (self.cell_width(scale), line_height(scale));
        let Rect {
            left,
            top,
            width,
            height,
        } = place(canvas.area, cell, line);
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
        let color = match counter {
            Some((_, 0)) => super::ERROR_COLOR,
            _ => theme.dim,
        };
        let counter = match counter {
            None => String::new(),
            Some((Some(at), count)) => format!("{}/{count}", at + 1),
            Some((None, count)) => count.to_string(),
        };

        let at = left + (MARGIN + FIELD + 0.5) * cell;
        self.write(canvas, scale, &counter, (at, y), color);
        let buttons = left + (MARGIN + FIELD + COUNTER) * cell;
        for (index, sign) in BUTTONS.iter().enumerate() {
            let from = buttons + index as f32 * BUTTON * cell;
            let lit = self.hover == Hover::Find(index);
            if lit {
                let fill = blend(theme.chrome, theme.selection, super::HOVER_BUTTON);
                canvas.round((from, from + BUTTON * cell), y, line, 3.0 * scale, fill);
            }
            let width = self.measure(*sign, scale);
            let at = from + (BUTTON * cell - width) / 2.0;
            let color = if lit { theme.text } else { theme.dim };
            self.write(canvas, scale, *sign, (at, y), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findbar_buttons_and_field_are_hit_where_they_are_drawn() {
        let mut painter = Painter::new();
        let area = Area {
            left: 0,
            top: 0,
            width: 1000,
            height: 600,
        };
        let (cell, line) = (painter.cell_width(1.0), line_height(1.0));
        let frame = place(area, cell, line);
        let y = f64::from(frame.top) + frame.height as f64 / 2.0;
        let buttons = frame.left + (MARGIN + FIELD + COUNTER) * cell;
        for button in 0..BUTTONS.len() {
            let x = buttons + (button as f32 + 0.5) * BUTTON * cell;
            assert_eq!(
                painter.findbar_at((f64::from(x), y), 1.0, area),
                Some(Some(button))
            );
        }
        // В окошке, но на счётчике - не кнопка; мимо окошка - `None`.
        let counter = f64::from(buttons - cell);
        assert_eq!(painter.findbar_at((counter, y), 1.0, area), Some(None));
        assert_eq!(painter.findbar_at((5.0, y), 1.0, area), None);
        let input = super::super::Input {
            text: "поиск",
            caret: 0,
            selection: None,
        };
        let x = f64::from(frame.left + MARGIN * cell + 2.0 * cell);
        assert_eq!(painter.findbar_input((x, y), 1.0, area, input), Some(2));
        assert_eq!(painter.findbar_input((counter, y), 1.0, area, input), None);
    }
}
