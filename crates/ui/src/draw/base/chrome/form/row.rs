//! Строка раздела: подпись, пояснение и контрол, выбор клавишами и часть под указателем.

use super::control::{control_edges, segment_edges, value_spot};
use super::layout::{Frame, RowPlacement, grid};
use super::{CARD_GAP, CONTROL, Control, Field, HAIR, Part, ROW_PAD, Spot};
use crate::draw::base::{
    Face, Painter, Rect,
    kit::{Canvas, FieldState, Input, Role, Target, blend},
    size,
};

impl Painter {
    /// Строка раздела с верхом `top`: `picked` - выбрана клавишами, `part` - часть под
    /// указателем (`Some(None)` - вся строка).
    pub(super) fn form_row<A>(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        frame: Frame,
        (index, row, top, place): (usize, &Field<A>, f32, &RowPlacement),
        (picked, part, editing): (bool, Option<Option<Part>>, Option<Input>),
    ) {
        let theme = self.theme;
        let lit = part.is_some();
        let spot = |part| Target::Form(Spot::Row(index, part));
        match &row.control {
            Control::Group => {
                let y = top as i32;
                let x = frame.left;
                let wide = self.write(canvas, scale, Face::Strong, &row.label, (x, y), theme.text);
                if !row.caption.is_empty() {
                    let at = (x + wide + 8.0 * scale, y + scale as i32);
                    self.write(canvas, scale, Face::Caption, &row.caption, at, theme.dim);
                }
            }
            Control::Note => {
                let at = (
                    frame.left,
                    Face::Caption.centered(top as i32, place.height as usize, scale),
                );
                self.write(canvas, scale, Face::Caption, &row.label, at, theme.dim);
            }
            Control::Cards(cards, selected) => {
                let (per, (width, height)) = grid(cards, frame.column, scale);
                let gap = CARD_GAP * scale;
                for (at, card) in cards.iter().enumerate() {
                    let x = frame.left + (at % per) as f32 * (width + gap);
                    let y = top + (at / per) as f32 * (height + gap);
                    let place = Rect {
                        left: x,
                        top: y as i32,
                        width,
                        height: height as usize,
                    };
                    self.hit(canvas, place, spot(Some(Part::Pick(at))), Role::Toggle);
                    let hovered = part == Some(Some(Part::Pick(at)));
                    let focus = picked && at == *selected;
                    self.card(
                        canvas,
                        scale,
                        card,
                        (x, y, width, height),
                        (at == *selected, hovered, focus),
                    );
                }
            }
            control => {
                let y = top as i32;
                let tall = place.height as usize;
                let hair = size(1.0, scale);
                let (x, wide) = (frame.left + place.left, place.width);
                let left = x + ROW_PAD * scale;
                let right = x + wide - ROW_PAD * scale;
                if place.framed.is_some_and(|(first, _)| !first) {
                    let line = blend(theme.background, theme.text, HAIR);
                    canvas.fill(left, right, y, hair, line);
                }
                // Пункт сетки без рамки: под указателем - подложка.
                if place.framed.is_none() && lit {
                    let fill = blend(theme.background, theme.text, crate::draw::base::FILL_HOVER);
                    canvas.round((x, x + wide), y, tall, 6.0 * scale, fill);
                }
                let (from, to) = control_edges(self, control, right, scale);
                let control_top = y + (tall as i32 - size(CONTROL, scale) as i32) / 2;
                let high = size(CONTROL, scale);
                // У значения с кнопками и сегментов нажимается только сам контрол.
                match control {
                    Control::Stepper(_, off) => {
                        let half = (to - from) / 2.0;
                        let steps = [Part::Less, Part::More];
                        for (index, (step, &off)) in steps.into_iter().zip(off).enumerate() {
                            let place = Rect {
                                left: from + index as f32 * half,
                                top: control_top,
                                width: half,
                                height: high,
                            };
                            self.hit_off(canvas, place, spot(Some(step)), Role::Button, off);
                        }
                    }
                    Control::Segments(items, _) => {
                        let edges = segment_edges(self, items, from, scale);
                        for (part, (left, right)) in edges.into_iter().enumerate() {
                            let place = Rect {
                                left,
                                top: control_top,
                                width: right - left,
                                height: high,
                            };
                            self.hit(canvas, place, spot(Some(Part::Pick(part))), Role::Toggle);
                        }
                    }
                    _ => {
                        let place = Rect {
                            left: x,
                            top: y,
                            width: wide,
                            height: tall,
                        };
                        let role = match control {
                            Control::Toggle(_) | Control::Tile(_) => Role::Toggle,
                            _ => Role::Button,
                        };
                        self.hit(canvas, place, spot(None), role);
                    }
                }
                // Подпись и мелко за ней пояснение или состояние - в одну строку.
                let room = (from - left - 16.0 * scale).max(0.0);
                let label = self.fit(Face::Body, &row.label, room, scale).into_owned();
                let at = (left, Face::Body.centered(y, tall, scale));
                let used = self.write(canvas, scale, Face::Body, &label, at, theme.text);
                let rest = room - used - 8.0 * scale;
                if !row.caption.is_empty() && rest > 0.0 {
                    let caption = self
                        .fit(Face::Caption, &row.caption, rest, scale)
                        .into_owned();
                    let at = (
                        left + used + 8.0 * scale,
                        Face::Caption.centered(y, tall, scale),
                    );
                    self.write(canvas, scale, Face::Caption, &caption, at, theme.dim);
                }
                if let Control::Value(value) = control {
                    let spot = value_spot((from, to, control_top), scale, theme.background);
                    let input = editing.unwrap_or(Input {
                        text: value,
                        caret: None,
                        selection: None,
                    });
                    let look = FieldState {
                        id: index,
                        focus: picked,
                        error: false,
                    };
                    return self.input_field(canvas, scale, spot, input, look);
                }
                self.control(
                    canvas,
                    scale,
                    control,
                    (from, to, control_top),
                    (picked, lit, part.flatten()),
                );
            }
        }
    }
}
