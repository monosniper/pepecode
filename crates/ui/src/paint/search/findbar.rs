//! Окошко поиска по файлу в правом верхнем углу редактора, как в IDEA: значок поиска, строка
//! ввода, счётчик найденного, кнопки к предыдущему, следующему и закрытия.

use crate::paint::{
    Face, Painter, Rect,
    kit::{
        Area, Canvas, FieldSpot, FindButton, Ghost, Icon, Layer, Lift, Look, Role, Size, Target,
    },
    size,
};
use crate::text::{Phrase, Text, t};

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
const WIDEST: &str = t(Text::NoMatchesTitle);

/// Кнопки окошка по порядку.
const BUTTONS: [(FindButton, Icon); 3] = [
    (FindButton::Previous, Icon::ArrowUp),
    (FindButton::Next, Icon::ArrowDown),
    (FindButton::Close, Icon::X),
];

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

    /// Строка ввода окошка: от значка поиска до счётчика по всей высоте окошка, без своей
    /// рамки.
    fn findbar_field(&mut self, scale: f32, area: Area) -> FieldSpot {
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
    /// В карте попаданий: кнопки окошка - `Target::Find` (`Button`), поле - своим полем ввода.
    pub fn findbar(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        input: crate::paint::Input,
        counter: Option<(Option<usize>, usize)>,
    ) {
        let theme = self.theme;
        let parts = self.findbar_parts(scale, canvas.area);
        let frame = parts.frame;
        let canvas = &mut canvas.above(Layer::Over);
        self.float(canvas, scale, frame, Lift::Low);
        let icon_top = Size::S16.top(frame.top, frame.height, scale);
        let icon = frame.left + LEFT * scale;
        self.icons.draw(
            canvas,
            scale,
            Icon::Search,
            Size::S16,
            (icon, icon_top),
            theme.dim,
        );
        let spot = self.findbar_field(scale, canvas.area);
        let look = Look {
            id: 0,
            focus: true,
            error: false,
        };
        self.input_field(canvas, scale, spot, input, look);
        let (text, color) = match counter {
            None => (String::new(), theme.dim),
            Some((_, 0)) => (WIDEST.to_owned(), theme.error),
            Some((Some(at), count)) => (
                Phrase::OfTotal {
                    at: at + 1,
                    total: count,
                }
                .to_string(),
                theme.dim,
            ),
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
        for (&(target, sign), &button) in BUTTONS.iter().zip(&parts.buttons) {
            let ghost = Ghost {
                rect: button,
                radius: 4.0,
                surface: theme.raised,
                target: Target::Find(target),
                role: Role::Button,
                // К соседнему вхождению - только когда они есть.
                disabled: target != FindButton::Close
                    && counter.is_none_or(|(_, count)| count == 0),
            };
            self.icon_button(canvas, scale, (sign, self.theme.dim), ghost, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findbar_buttons_field_and_surface_are_in_the_map_above_the_editor() {
        let mut painter = Painter::new();
        let (width, height) = (1000, 600);
        let area = Area {
            left: 0,
            top: 0,
            width,
            height,
        };
        let parts = painter.findbar_parts(1.0, area);
        let input = crate::paint::Input {
            text: "поиск",
            caret: Some(0),
            selection: None,
        };
        let mut pixels = vec![0; width * height];
        let mut canvas = Canvas::new(&mut pixels, width, area);
        painter.zone(
            &canvas,
            crate::paint::Zone::Pane,
            crate::paint::kit::Role::Text,
        );
        painter.findbar(&mut canvas, 1.0, input, None);
        let middle = |rect: Rect| {
            (
                f64::from(rect.left + rect.width / 2.0),
                f64::from(rect.top) + rect.height as f64 / 2.0,
            )
        };
        let at = |painter: &Painter, point| {
            let hit = painter.hits().at(point);
            hit.map(|hit| (hit.target, hit.layer))
        };
        // Без найденного к соседнему вхождению не перейти: эти кнопки отключены.
        for (&(target, _), &button) in BUTTONS.iter().zip(&parts.buttons) {
            assert_eq!(
                at(&painter, middle(button)),
                Some((Target::Find(target), Layer::Over))
            );
            let off = (painter.hits().at(middle(button))).is_some_and(|hit| hit.disabled);
            assert_eq!(off, target != FindButton::Close);
        }
        let y = middle(parts.frame).1;
        // В окошке на счётчике - его поверхность, мимо окошка - редактор.
        let counter = f64::from(parts.counter.0 + 2.0);
        let float = Target::Zone(crate::paint::Zone::Float);
        assert_eq!(at(&painter, (counter, y)), Some((float, Layer::Over)));
        let pane = Target::Zone(crate::paint::Zone::Pane);
        assert_eq!(at(&painter, (5.0, y)), Some((pane, Layer::Base)));
        assert!(parts.frame.right() <= 1000.0 - AWAY);
        let cell = painter.measure(Face::Mono, "п", 1.0);
        let x = f64::from(parts.field.0 + 2.0 * cell);
        assert_eq!(at(&painter, (x, y)), Some((Target::Field(0), Layer::Over)));
        let field = painter.field_spot(0).expect("поле окошка");
        assert_eq!(painter.field_hit(1.0, field, input, (x, y)), Some(2));
    }
}
