//! Поле ввода: рамка по состоянию, текст с выделением и курсором; символ под указателем.

use super::Pen;
use crate::{
    draw::base::{
        FIELD_PAD, FieldSpot, INLINE, Input, Rect, STATUS, Status,
        kit::{
            Frame,
            field::{CARET, stop},
        },
    },
    draw::{Area, Face, Fonts, Icon, Look, Scale, Size},
};

/// Состояние поля.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FieldLook {
    pub focus: bool,
    /// Под указателем.
    pub lit: bool,
    pub error: bool,
}

/// Сдвиг текста поля влево: курсор виден всегда.
fn shift(stops: &[f32], (width, scale): (f32, Scale), input: Input) -> f32 {
    let at = stop(stops, input.caret.unwrap_or(0));

    (at + CARET * scale.ui - width).max(0.0)
}

/// Символ поля `input` на месте `spot` у колонки `x`: ближайшая граница, и за краями поля.
pub fn field_at((fonts, scale): (&Fonts, Scale), spot: FieldSpot, input: Input, x: f64) -> usize {
    let line = fonts.lay(spot.face, input.text, scale);
    let stops = line.stops();
    let x = (x - f64::from(spot.text.0)) as f32 + shift(stops, (spot.text.1, scale), input);
    let away = |at: usize| (stop(stops, at) - x).abs();

    (0..=input.text.chars().count())
        .min_by(|&a, &b| away(a).total_cmp(&away(b)))
        .unwrap_or(0)
}

/// Поле строки ввода на месте строки статуса шириной `width` после подписи `label`: до правого
/// края, пунктов справа при строке ввода нет (`Painter::status_spot`).
pub fn status_field((look, fonts): (&Look, &Fonts), width: usize, label: &str) -> FieldSpot {
    let scale = look.scale;
    let (gap, pad, side) = (
        Status::GAP * scale.ui,
        FIELD_PAD * scale.ui,
        Status::LEFT * scale.ui,
    );
    let left = side + fonts.width(Face::Caption, label, scale) + 2.0 * pad;
    let right = width as f32 - side - gap - pad;
    let room = (right - left).max(1.0);
    let (height, inline) = (scale.size(STATUS), scale.size(INLINE));

    FieldSpot {
        rect: Rect {
            left: left - pad,
            top: (height as i32 - inline as i32) / 2,
            width: room + 2.0 * pad,
            height: inline,
        },
        text: (left, room),
        face: Face::Mono,
        frame: Some(Frame {
            radius: 4.0,
            under: look.theme.chrome,
        }),
    }
}

impl Pen<'_> {
    /// Строка набора окошка: значок, поле в фокусе, у пустого - надпись `empty`, черта снизу.
    pub fn query_bar(&mut self, spot: FieldSpot, (icon, empty): (Icon, &str), input: Input) {
        let (rect, dim) = (spot.rect, self.look.theme.dim);
        let Rect {
            left, top, height, ..
        } = rect;
        self.icon(icon, Size::S16, (left + self.ui(16.0), top, height), dim);
        if input.text.is_empty() {
            let at = (
                spot.text.0,
                self.look.scale.centered(Face::Body, top, height),
            );
            self.write(Face::Body, empty, at, dim);
        }
        let focus = FieldLook {
            focus: true,
            ..FieldLook::default()
        };
        self.field(spot, input, focus);
        let ring = self.look.scale.size(1.0);
        let rule = top + (height - ring) as i32;
        let hair = self.raised_hair();
        self.out.fill((left, rect.right()), rule, ring, hair);
    }

    pub fn field(&mut self, spot: FieldSpot, input: Input, look: FieldLook) {
        let (theme, scale) = (&self.look.theme, self.look.scale);
        let (rect, face) = (spot.rect, spot.face);
        if let Some(frame) = spot.frame {
            let radius = self.ui(frame.radius);
            if look.focus {
                self.focus_ring(rect, radius, frame.under);
            }
            let edge = match (look.error, look.lit) {
                (true, _) => theme.error,
                (false, true) => theme.dim,
                _ => theme.control,
            };
            let ring = scale.size(1.0) as f32;
            let (edges, place) = ((rect.left, rect.right()), (rect.top, rect.height));
            self.ringed(edges, place, (radius, ring), (edge, theme.inset));
        }
        let (x, width) = spot.text;
        let (left, y) = (x.max(0.0), scale.centered(face, rect.top, rect.height));
        let line = self.fonts.lay(face, input.text, scale);
        let stops = line.stops();
        let origin = x - left.floor() - shift(stops, (width, scale), input);
        let clip = Area {
            left: left as usize,
            top: 0,
            width: width.ceil() as usize,
            height: (rect.top + rect.height as i32).max(0) as usize,
        };
        self.out.part(clip, |out| {
            let tall = scale.line(face);
            if let Some((from, to)) = input.selection {
                let edges = (origin + stop(stops, from), origin + stop(stops, to));
                out.fill(edges, y, tall, theme.selection);
            }
            out.text(&line, (origin, y), theme.text);
            if let Some(caret) = input.caret.filter(|_| look.focus) {
                let caret = origin + stop(stops, caret);
                let thick = (CARET * scale.ui).round().max(1.0);
                out.fill((caret, caret + thick), y, tall, theme.cursor);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::same;
    use super::*;
    use crate::{
        draw::USUAL,
        draw::base::{
            Painter, Target,
            kit::{FieldState, Frame},
        },
    };

    fn spot(width: f32, framed: bool) -> FieldSpot {
        FieldSpot {
            rect: Rect {
                left: 20.5,
                top: 20,
                width: width + 20.0,
                height: 40,
            },
            text: (30.5, width),
            face: Face::Mono,
            frame: framed.then_some(Frame {
                radius: 6.0,
                under: 0x202020,
            }),
        }
    }

    fn input(text: &str, caret: usize, selection: Option<(usize, usize)>) -> Input<'_> {
        Input {
            text,
            caret: Some(caret),
            selection,
        }
    }

    #[test]
    fn field_is_drawn_as_by_the_painter() {
        let long = "длинная строка поиска, которой не хватает ширины поля";
        let texts = [
            input("", 0, None),
            input("поиск", 2, Some((1, 4))),
            input(long, 53, Some((30, 53))),
            input(long, 0, None),
        ];
        for text in texts {
            for bits in 0..8 {
                let (focus, lit, error) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
                let spot = spot(200.0, true);
                let state = FieldState {
                    id: 0,
                    focus,
                    error,
                };
                same(
                    |painter, canvas, ui| {
                        let own = if lit {
                            Target::Field(0)
                        } else {
                            Target::Nothing
                        };
                        painter.hover(own);
                        painter.input_field(canvas, ui, spot, text, state);
                    },
                    |pen| pen.field(spot, text, FieldLook { focus, lit, error }),
                );
            }
            let (spot, sign) = (spot(200.0, false), (Icon::Search, "Найти"));
            same(
                |painter, canvas, ui| painter.query_bar(canvas, ui, spot, sign, text),
                |pen| pen.query_bar(spot, sign, text),
            );
        }
    }

    #[test]
    fn point_is_the_nearest_boundary_of_the_shown_text() {
        let (mut painter, fonts) = (Painter::new(), Fonts::new());
        let long = "a".repeat(100);
        for (text, caret) in [("", 0), ("поиск", 2), (&long, 0), (&long, 100), (&long, 40)] {
            let (spot, input) = (spot(150.0, true), input(text, caret, None));
            for x in (-40..400).step_by(7) {
                let x = f64::from(x);
                let theirs = painter.field_hit(1.0, spot, input, (x, 30.0));
                let own = field_at((&fonts, USUAL.scale), spot, input, x);
                assert_eq!(Some(own), theirs, "{text} {caret} {x}");
            }
        }
    }
}
