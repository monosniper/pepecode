//! Окошко поиска по файлу в правом верхнем углу редактора, как в IDEA: значок поиска, строка
//! ввода, счётчик найденного, кнопки к предыдущему, следующему и закрытия.

use super::{Area, Canvas, Face, Hover, Painter, Rect, float::Lift, icons, size};

/// Размеры при масштабе 1 (`pc-search.is-floating`): ширина и высота окошка, поля слева и
/// справа, отступ от верха и от полосы прокрутки, кнопка-значок, промежуток.
const WIDTH: f32 = 440.0;
const HEIGHT: f32 = 36.0;
const LEFT: f32 = 12.0;
const RIGHT: f32 = 4.0;
const TOP: f32 = 8.0;
const AWAY: f32 = 22.0;
const BUTTON: f32 = 24.0;
const GAP: f32 = 4.0;
/// Самый широкий счётчик: место под него не зависит от числа найденного.
const WIDEST: &str = "Нет совпадений";

/// Кнопки окошка по порядку: к предыдущему, к следующему, закрыть.
pub const BUTTONS: [char; 3] = [icons::UP, icons::DOWN, icons::CLOSE];

/// Части окошка: оно само, строка ввода (левый край и ширина), счётчик и кнопки.
struct Parts {
    frame: Rect,
    field: (f32, f32),
    counter: (f32, f32),
    buttons: [Rect; 3],
}

impl Painter {
    fn findbar_parts(&mut self, scale: f32, area: Area) -> Parts {
        let width = (WIDTH * scale).min(area.width as f32);
        let height = size(HEIGHT, scale);
        let left = (area.width as f32 - width - AWAY * scale).max(0.0);
        let frame = Rect {
            left,
            top: (TOP * scale) as i32,
            width,
            height,
        };
        let side = size(BUTTON, scale);
        let button_top = frame.top + (height as i32 - side as i32) / 2;
        let mut right = frame.right() - RIGHT * scale;
        let mut buttons = [frame; 3];
        for button in buttons.iter_mut().rev() {
            right -= side as f32;
            *button = Rect {
                left: right,
                top: button_top,
                width: side as f32,
                height: side,
            };
            right -= GAP * scale;
        }
        let counter_width = self.measure(Face::Small, WIDEST, scale) + 12.0 * scale;
        let counter = (right - counter_width, counter_width);
        let field_left = left + (LEFT + 16.0 + 8.0) * scale;
        let field = (field_left, (counter.0 - 8.0 * scale - field_left).max(0.0));

        Parts {
            frame,
            field,
            counter,
            buttons,
        }
    }

    /// Кнопка окошка под точкой `point` редактора: 0 - к предыдущему, 1 - к следующему,
    /// 2 - закрыть; `Some(None)` - в окошке, но не на кнопке; `None` - мимо окошка.
    pub fn findbar_at(
        &mut self,
        point: (f64, f64),
        scale: f32,
        area: Area,
    ) -> Option<Option<usize>> {
        let parts = self.findbar_parts(scale, area);

        (parts.frame.contains(point)).then(|| {
            parts
                .buttons
                .iter()
                .position(|button| button.contains(point))
        })
    }

    /// Символ строки ввода окошка под точкой `point`; `None` - мимо неё.
    pub fn findbar_input(
        &mut self,
        point: (f64, f64),
        scale: f32,
        area: Area,
        input: super::Input,
    ) -> Option<usize> {
        let parts = self.findbar_parts(scale, area);
        let (left, width) = parts.field;
        let inside = parts.frame.contains(point)
            && point.0 >= f64::from(left) - 4.0
            && point.0 < f64::from(left + width);
        let dx = point.0 - f64::from(left);

        inside.then(|| self.field_at(Face::Mono, scale, width, input, dx))
    }

    /// Рисует окошко: набранное в поле `input` и счётчик `counter`: номер выделенного
    /// вхождения от нуля, если оно выделено, и число вхождений ("3 из 17").
    pub fn findbar(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        input: super::Input,
        counter: Option<(Option<usize>, usize)>,
    ) {
        let theme = self.theme;
        let parts = self.findbar_parts(scale, canvas.area);
        let frame = parts.frame;
        self.float(canvas, scale, frame, Lift::Low);
        let icon_top = Face::Icon.centered(frame.top, frame.height, scale);
        let icon = frame.left + LEFT * scale;
        self.sign(canvas, scale, icons::SEARCH, icon, icon_top, theme.dim);
        let (left, width) = parts.field;
        let top = Face::Mono.centered(frame.top, frame.height, scale);
        self.field(canvas, scale, Face::Mono, (left, top, width), input);
        let (text, color) = match counter {
            None => (String::new(), theme.dim),
            Some((_, 0)) => (WIDEST.to_owned(), theme.error),
            Some((Some(at), count)) => (format!("{} из {count}", at + 1), theme.dim),
            Some((None, count)) => (count.to_string(), theme.dim),
        };
        let (from, room) = parts.counter;
        let wide = self.measure(Face::Small, &text, scale);
        let at = (
            from + room - 6.0 * scale - wide,
            Face::Small.centered(frame.top, frame.height, scale),
        );
        self.write(canvas, scale, Face::Small, &text, at, color);
        // Черта между счётчиком и кнопками.
        let ring = size(1.0, scale);
        let rule = from + room + 2.0 * scale;
        let tall = size(24.0, scale);
        let rule_top = frame.top + (frame.height as i32 - tall as i32) / 2;
        canvas.fill(rule, rule + ring as f32, rule_top, tall, self.raised_hair());
        for (index, (&sign, &button)) in BUTTONS.iter().zip(&parts.buttons).enumerate() {
            let lit = self.hover == Hover::Find(index);
            self.icon_button(canvas, scale, sign, button, (lit, false));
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
        let parts = painter.findbar_parts(1.0, area);
        let middle = |rect: Rect| {
            (
                f64::from(rect.left + rect.width / 2.0),
                f64::from(rect.top) + rect.height as f64 / 2.0,
            )
        };
        for (index, &button) in parts.buttons.iter().enumerate() {
            assert_eq!(
                painter.findbar_at(middle(button), 1.0, area),
                Some(Some(index))
            );
        }
        let y = middle(parts.frame).1;
        // В окошке, но на счётчике - не кнопка; мимо окошка - `None`.
        let counter = f64::from(parts.counter.0 + 2.0);
        assert_eq!(painter.findbar_at((counter, y), 1.0, area), Some(None));
        assert_eq!(painter.findbar_at((5.0, y), 1.0, area), None);
        assert!(parts.frame.right() <= 1000.0 - AWAY);
        let input = super::super::Input {
            text: "поиск",
            caret: 0,
            selection: None,
        };
        let cell = painter.measure(Face::Mono, "п", 1.0);
        let x = f64::from(parts.field.0 + 2.0 * cell);
        assert_eq!(painter.findbar_input((x, y), 1.0, area, input), Some(2));
        assert_eq!(painter.findbar_input((counter, y), 1.0, area, input), None);
    }
}
