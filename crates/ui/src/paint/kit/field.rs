//! Поле ввода - один элемент на все места: место на холсте, отрисовка текста с выделением и
//! курсором, рамка по состоянию (`pc-field`: покой, наведение, фокус) и попадание указателя.
//! Поле само оставляет своё место в карте кадра с текстовым указателем.

use super::{Canvas, Icon, Size, Target, hits::Role, labels};
use crate::paint::{Face, Painter, Rect, size};

/// Курсор поля - брусок шириной 2.
const CARET: f32 = 2.0;

/// Поле ввода для отрисовки: текст, курсор (`None` - поле не правится) и выделение, номера
/// символов.
#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub text: &'a str,
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
}

/// Рамка поля: скругление при масштабе 1 и цвет поверхности под полем (по нему - кольцо фокуса).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Frame {
    pub(crate) radius: f32,
    pub(crate) under: u32,
}

/// Место поля на холсте.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldSpot {
    /// Где поле принимает указатель; у поля в рамке - сама рамка.
    pub(crate) rect: Rect,
    /// Левый край и ширина текста; текст стоит посередине `rect` по высоте.
    pub(crate) text: (f32, f32),
    pub(crate) face: Face,
    /// `None` - строка набора окошка без своей рамки.
    pub(crate) frame: Option<Frame>,
}

/// Поле в карте кадра (`Target::Field`): на экране настроек - номер его строки, в остальных
/// местах поле одно, 0; в фокусе ли оно; с ошибкой ли (рамка `error`).
#[derive(Clone, Copy, Default)]
pub(crate) struct FieldState {
    pub(crate) id: usize,
    pub(crate) focus: bool,
    pub(crate) error: bool,
}

impl Painter {
    /// Строка набора окошка на месте поля `spot`: значок `icon`, поле в фокусе с надписью
    /// `empty` у пустого, волосяная черта под строкой.
    pub(in crate::paint) fn query_bar(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        spot: FieldSpot,
        (icon, empty): (Icon, &str),
        input: Input,
    ) {
        let (rect, dim) = (spot.rect, self.theme.dim);
        let at = (
            rect.left + 16.0 * scale,
            Size::S16.top(rect.top, rect.height, scale),
        );
        self.icons.draw(canvas, scale, icon, Size::S16, at, dim);
        if input.text.is_empty() {
            let at = (
                spot.text.0,
                Face::Body.centered(rect.top, rect.height, scale),
            );
            self.write(canvas, scale, Face::Body, empty, at, dim);
        }
        let look = FieldState {
            id: 0,
            focus: true,
            error: false,
        };
        self.input_field(canvas, scale, spot, input, look);
        let ring = size(1.0, scale);
        let rule = rect.top + (rect.height - ring) as i32;
        canvas.fill(rect.left, rect.right(), rule, ring, self.raised_hair());
    }

    /// Рисует поле `input` на месте `spot` и оставляет его в карте кадра: рамку по состоянию
    /// (покой - `control`, под указателем - `dim`, фокус `look` - `accent` с мягким кольцом,
    /// ошибка - `error`), выделение на подложке, курсор - только в фокусе.
    pub(in crate::paint) fn input_field(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        spot: FieldSpot,
        input: Input,
        look: FieldState,
    ) {
        let theme = self.theme;
        let rect = spot.rect;
        let target = Target::Field(look.id);
        self.hit(canvas, rect, target, Role::Input);
        let area = canvas.area;
        let (left, top) = (area.left as f32, area.top as i32);
        let placed = FieldSpot {
            rect: Rect {
                left: rect.left + left,
                top: rect.top + top,
                ..rect
            },
            text: (spot.text.0 + left, spot.text.1),
            ..spot
        };
        let lit = self.hover == target;
        if let Some(frame) = spot.frame {
            let radius = frame.radius * scale;
            if look.focus {
                self.focus_ring(canvas, scale, rect, radius, frame.under);
            }
            let edge = match (look.error, lit) {
                (true, _) => theme.error,
                (false, true) => theme.dim,
                _ => theme.control,
            };
            let ring = (radius, size(1.0, scale) as f32);
            let place = (rect.top, rect.height);
            let edges = (rect.left, rect.right());
            canvas.ringed(edges, place, ring, (edge, theme.inset));
        }
        let face = spot.face;
        let (x, width) = spot.text;
        let y = face.centered(rect.top, rect.height, scale);
        let shift = self.field_shift(face, scale, width, input);
        let line = face.line(scale);
        let left = x.max(0.0);
        let mut clip = canvas.part(left as usize, 0, width.ceil() as usize, usize::MAX);
        let origin = x - left.floor() - shift;
        let laid = labels::label(&mut self.labels, &mut self.fonts, face, input.text, scale);
        let stops = laid.stops.clone();
        if !self.mute {
            self.fields.push((look.id, placed, shift, stops.clone()));
        }
        if let Some((from, to)) = input.selection {
            let (from, to) = (stop(&stops, from), stop(&stops, to));
            clip.fill(origin + from, origin + to, y, line, theme.selection);
        }
        let laid = labels::label(&mut self.labels, &mut self.fonts, face, input.text, scale);
        crate::paint::draw(
            &mut clip,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            origin,
            y,
            theme.text,
        );
        if let Some(caret) = input.caret.filter(|_| look.focus) {
            let caret = origin + stop(&stops, caret);
            let thick = (CARET * scale).round().max(1.0);
            clip.fill(caret, caret + thick, y, line, theme.cursor);
        }
    }

    /// Место поля `id` в пикселях окна, оставленное в прошлом кадре.
    pub fn field_spot(&self, id: usize) -> Option<FieldSpot> {
        (self.fields.iter().rev())
            .find(|(at, ..)| *at == id)
            .map(|(_, spot, ..)| *spot)
    }

    /// Символ поля `id` прошлого кадра у точки окна `point`: ближайшая граница, за краями поля -
    /// по горизонтали.
    pub fn field_at(&self, id: usize, point: (f64, f64)) -> Option<usize> {
        let (_, spot, shift, stops) = self.fields.iter().rev().find(|(at, ..)| *at == id)?;
        let x = (point.0 - f64::from(spot.text.0)) as f32 + shift;

        (0..stops.len().max(1)).min_by(|&a, &b| {
            let (a, b) = (stop(stops, a) - x, stop(stops, b) - x);
            a.abs().total_cmp(&b.abs())
        })
    }

    /// Символ поля `input` на месте `spot` у точки `point`: ближайшая граница, и за краями
    /// поля - по горизонтали.
    pub fn field_hit(
        &mut self,
        scale: f32,
        spot: FieldSpot,
        input: Input,
        point: (f64, f64),
    ) -> Option<usize> {
        let (left, width) = spot.text;
        let shift = self.field_shift(spot.face, scale, width, input);
        let laid = labels::label(
            &mut self.labels,
            &mut self.fonts,
            spot.face,
            input.text,
            scale,
        );
        let x = (point.0 - f64::from(left)) as f32 + shift;
        let count = input.text.chars().count();

        (0..=count).min_by(|&a, &b| {
            let (a, b) = (stop(&laid.stops, a) - x, stop(&laid.stops, b) - x);
            a.abs().total_cmp(&b.abs())
        })
    }

    /// Сдвиг текста поля шириной `width` влево: курсор всегда виден.
    fn field_shift(&mut self, face: Face, scale: f32, width: f32, input: Input) -> f32 {
        let laid = labels::label(&mut self.labels, &mut self.fonts, face, input.text, scale);
        let at = stop(&laid.stops, input.caret.unwrap_or(0));

        (at + CARET * scale - width).max(0.0)
    }
}

/// Граница символа `index` по границам `stops` разложенной строки; за концом - её конец.
fn stop(stops: &[f32], index: usize) -> f32 {
    stops
        .get(index)
        .or(stops.last())
        .copied()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Area;

    fn spot(width: f32) -> FieldSpot {
        FieldSpot {
            rect: Rect {
                left: 10.0,
                top: 0,
                width: width + 20.0,
                height: 28,
            },
            text: (20.0, width),
            face: Face::Mono,
            frame: Some(Frame {
                radius: 6.0,
                under: 0,
            }),
        }
    }

    #[test]
    fn query_bar_is_a_field_with_a_rule_under_it() {
        let mut painter = Painter::new();
        let width = 300;
        let mut pixels = vec![0; width * 40];
        let canvas = &mut crate::paint::tests::whole(&mut pixels, width);
        let spot = FieldSpot {
            frame: None,
            ..spot(200.0)
        };
        let input = Input {
            text: "",
            caret: Some(0),
            selection: None,
        };
        painter.begin();
        painter.query_bar(canvas, 1.0, spot, (Icon::Search, "Ветка"), input);
        let hit = painter.hits().at((100.0, 10.0)).map(|hit| hit.role);
        assert_eq!(hit, Some(Role::Input));
        assert_eq!(pixels[27 * width + 100], painter.raised_hair());
    }

    #[test]
    fn field_keeps_the_caret_in_view_and_hits_the_nearest_boundary() {
        let mut painter = Painter::new();
        let text = "a".repeat(100);
        let input = |caret| Input {
            text: &text,
            caret: Some(caret),
            selection: None,
        };
        let cell = painter.measure(Face::Mono, "a", 1.0);
        assert_eq!(painter.field_shift(Face::Mono, 1.0, 50.0, input(0)), 0.0);
        let shift = painter.field_shift(Face::Mono, 1.0, 50.0, input(100));
        assert!(shift > 0.0 && 100.0 * cell - shift <= 50.0);
        let x = 20.0 + f64::from(3.4 * cell);
        assert_eq!(
            painter.field_hit(1.0, spot(500.0), input(0), (x, 5.0)),
            Some(3)
        );
        let end = painter.field_hit(1.0, spot(50.0), input(100), (69.0, 5.0));
        assert!(end.is_some_and(|end| (97..=100).contains(&end)));
        // Левее текста - его начало, правее - конец.
        assert_eq!(
            painter.field_hit(1.0, spot(500.0), input(0), (12.0, 5.0)),
            Some(0)
        );
        assert_eq!(
            painter.field_hit(1.0, spot(500.0), input(0), (-50.0, 5.0)),
            Some(0)
        );
        let short = Input {
            text: "ab",
            caret: Some(0),
            selection: None,
        };
        assert_eq!(
            painter.field_hit(1.0, spot(500.0), short, (400.0, 90.0)),
            Some(2)
        );
    }

    #[test]
    fn frame_follows_hover_and_focus_and_the_field_leaves_its_place() {
        let mut painter = Painter::new();
        let theme = painter.theme;
        let (width, height) = (200, 40);
        let paint = |painter: &mut Painter, look: FieldState, lit: bool| {
            painter.begin();
            painter.hover(match lit {
                true => Target::Field(look.id),
                false => Target::Nothing,
            });
            let mut pixels = vec![theme.raised; width * height];
            let area = Area {
                left: 0,
                top: 0,
                width,
                height,
            };
            let mut spot = spot(100.0);
            spot.rect.top = 6;
            spot.frame = Some(Frame {
                radius: 6.0,
                under: theme.raised,
            });
            let input = Input {
                text: "",
                caret: Some(0),
                selection: None,
            };
            painter.input_field(
                &mut Canvas::new(&mut pixels, width, area),
                1.0,
                spot,
                input,
                look,
            );
            // Левая черта рамки посередине высоты и пиксель кольца фокуса левее неё.
            (pixels[20 * width + 10], pixels[20 * width + 8])
        };
        let rest = paint(&mut painter, FieldState::default(), false);
        let hit = painter.hits().at((50.0, 20.0)).cloned();
        assert_eq!(
            hit.map(|hit| (hit.target, hit.role)),
            Some((Target::Field(0), Role::Input))
        );
        assert_eq!(painter.field_spot(0).map(|spot| spot.rect.left), Some(10.0));
        let lit = paint(
            &mut painter,
            FieldState {
                id: 3,
                focus: false,
                error: false,
            },
            true,
        );
        let focus = paint(
            &mut painter,
            FieldState {
                id: 3,
                focus: true,
                error: false,
            },
            true,
        );
        assert_eq!(rest, (theme.control, theme.raised));
        assert_eq!(lit.0, theme.dim);
        // В фокусе рамка - по наведению, снаружи кольцо фокуса (`focus-ring`).
        assert_eq!(focus, (theme.dim, theme.accent));
    }
}
