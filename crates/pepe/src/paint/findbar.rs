//! Окошко поиска по файлу в правом верхнем углу редактора, как в IDEA: значок поиска, строка
//! ввода, счётчик найденного, кнопки к предыдущему, следующему и закрытия.

use super::{
    Area, Canvas, Face, FieldSpot, Hover, Painter, Rect, button::Ghost, field::Look, float::Lift,
    icons, size,
};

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

    /// Строка ввода окошка: от значка поиска до счётчика по всей высоте окошка, без своей
    /// рамки.
    pub fn findbar_field(&mut self, scale: f32, area: Area) -> FieldSpot {
        let parts = self.findbar_parts(scale, area);
        let (left, width) = parts.field;

        FieldSpot {
            rect: Rect {
                left: left - 4.0 * scale,
                width: width + 4.0 * scale,
                ..parts.frame
            },
            text: (left, width),
            face: Face::Mono,
            frame: None,
        }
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
        let spot = self.findbar_field(scale, canvas.area);
        let look = Look {
            lit: false,
            focus: true,
        };
        self.input_field(canvas, scale, spot, input, look);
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
            let ghost = Ghost {
                rect: button,
                radius: 4.0,
                surface: theme.raised,
            };
            self.icon_button(canvas, scale, sign, ghost, (lit, false));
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
            caret: Some(0),
            selection: None,
        };
        let cell = painter.measure(Face::Mono, "п", 1.0);
        let x = f64::from(parts.field.0 + 2.0 * cell);
        let field = painter.findbar_field(1.0, area);
        assert_eq!(painter.field_hit(1.0, field, input, (x, y)), Some(2));
        assert!(field.rect.contains((x, y)) && !field.rect.contains((counter, y)));
    }
}
