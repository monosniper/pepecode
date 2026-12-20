//! Контрол строки: края, сегменты, поле значения и отрисовка.

use super::{CONTROL, CONTROL_PAD, Control, HAIR, Part, STEPPER, SWITCH, VALUE_MIN};
use crate::draw::base::{
    Face, Painter, Rect,
    kit::{Canvas, FieldSpot, Frame as FieldFrame, Icon, Size, blend},
    size,
};

/// Края контрола строки `row` в колонке с правым краем `right` (поля строки уже вычтены).
pub(crate) fn control_edges(
    painter: &mut Painter,
    control: &Control,
    right: f32,
    scale: f32,
) -> (f32, f32) {
    let pad = CONTROL_PAD * scale;
    let width = match control {
        Control::Toggle(_) | Control::Tile(_) => SWITCH.0 * scale,
        Control::Value(value) => {
            (painter.measure(Face::Body, value, scale) + 2.0 * pad).max(VALUE_MIN * scale)
        }
        Control::Button(label) => painter.measure(Face::Strong, label, scale) + 2.0 * pad,
        Control::Stepper(..) => STEPPER * scale,
        Control::Mark(_) => Size::S16.width(scale),
        Control::Segments(items, _) => {
            let items: f32 = (items.iter())
                .map(|item| painter.measure(Face::Body, item, scale) + 2.0 * pad)
                .sum();
            items + 4.0 * scale
        }
        _ => 0.0,
    };

    (right - width, right)
}

/// Края сегментов от левого края `left`.
pub(crate) fn segment_edges(
    painter: &mut Painter,
    items: &[String],
    left: f32,
    scale: f32,
) -> Vec<(f32, f32)> {
    let pad = CONTROL_PAD * scale;
    let mut x = left + 2.0 * scale;
    (items.iter())
        .map(|item| {
            let width = painter.measure(Face::Body, item, scale) + 2.0 * pad;
            x += width;
            (x - width, x)
        })
        .collect()
}

/// Поле значения между краями `from` и `to` с верхом `top`.
pub(crate) fn value_spot((from, to, top): (f32, f32, i32), scale: f32, under: u32) -> FieldSpot {
    let pad = CONTROL_PAD * scale;

    FieldSpot {
        rect: Rect {
            left: from,
            top,
            width: to - from,
            height: size(CONTROL, scale),
        },
        text: (from + pad, (to - from - 2.0 * pad).max(0.0)),
        face: Face::Body,
        frame: Some(FieldFrame { radius: 6.0, under }),
    }
}

impl Painter {
    /// Контрол строки между краями `from` и `to` с верхом `top`.
    pub(super) fn control(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        control: &Control,
        (from, to, top): (f32, f32, i32),
        (picked, lit, part): (bool, bool, Option<Part>),
    ) {
        let theme = self.theme;
        let tall = size(CONTROL, scale);
        let ring = scale.max(1.0);
        let pad = CONTROL_PAD * scale;
        let radius = 6.0 * scale;
        // Выбранный клавишами контрол - в кольце фокуса.
        if picked
            && !matches!(
                control,
                Control::Toggle(_) | Control::Tile(_) | Control::Mark(_)
            )
        {
            let rect = Rect {
                left: from,
                top,
                width: to - from,
                height: tall,
            };
            self.focus_ring(canvas, scale, rect, radius, theme.background);
        }
        let edge = theme.control;
        match control {
            Control::Toggle(on) | Control::Tile(on) => {
                let (wide, high) = (SWITCH.0 * scale, size(SWITCH.1, scale));
                let y = top + (tall as i32 - high as i32) / 2;
                if picked {
                    let rect = Rect {
                        left: from,
                        top: y,
                        width: wide,
                        height: high,
                    };
                    self.focus_ring(canvas, scale, rect, high as f32 / 2.0, theme.background);
                }
                let (track, knob) = match on {
                    true => (theme.accent, theme.background),
                    false => (theme.inset, if lit { theme.text } else { theme.muted }),
                };
                let border = if *on {
                    theme.accent
                } else if lit {
                    theme.dim
                } else {
                    theme.control
                };
                canvas.ringed(
                    (from, from + wide),
                    (y, high),
                    (high as f32 / 2.0, ring),
                    (border, track),
                );
                let dot = high as f32 - 6.0 * scale;
                let x = match on {
                    true => from + wide - 3.0 * scale - dot,
                    false => from + 3.0 * scale,
                };
                canvas.round(
                    (x, x + dot),
                    y + (3.0 * scale) as i32,
                    dot as usize,
                    dot / 2.0,
                    knob,
                );
            }
            Control::Button(label) => {
                let fill = if lit {
                    self.raised_hover()
                } else {
                    theme.raised
                };
                canvas.ringed((from, to), (top, tall), (radius, ring), (edge, fill));
                let text_top = Face::Strong.centered(top, tall, scale);
                self.write(
                    canvas,
                    scale,
                    Face::Strong,
                    label,
                    (from + pad, text_top),
                    theme.text,
                );
            }
            Control::Stepper(value, off) => {
                canvas.ringed((from, to), (top, tall), (radius, ring), (edge, theme.inset));
                let middle = (from + to) / 2.0;
                let half = (to - from) / 2.0;
                let steps = [(Icon::Minus, Part::Less), (Icon::Plus, Part::More)];
                for (index, (sign, step)) in steps.into_iter().enumerate() {
                    let x = from + index as f32 * half;
                    let hovered = lit && part == Some(step);
                    if hovered {
                        let fill = blend(theme.inset, theme.text, crate::draw::base::FILL_HOVER);
                        canvas.round(
                            (x + 2.0 * scale, x + half - 2.0 * scale),
                            top + 2 * ring as i32,
                            tall - 4 * ring as usize,
                            4.0 * scale,
                            fill,
                        );
                    }
                    let side = if index == 0 {
                        x + 6.0 * scale
                    } else {
                        to - 6.0 * scale - Size::S16.width(scale)
                    };
                    let color = match () {
                        _ if off[index] => theme.disabled,
                        _ if hovered => theme.text,
                        _ => theme.dim,
                    };
                    self.icons.draw(
                        canvas,
                        scale,
                        sign,
                        Size::S16,
                        (side, Size::S16.top(top, tall, scale)),
                        color,
                    );
                }
                let wide = self.measure(Face::Mono, value, scale);
                let text_top = Face::Mono.centered(top, tall, scale);
                self.write(
                    canvas,
                    scale,
                    Face::Mono,
                    value,
                    (middle - wide / 2.0, text_top),
                    theme.text,
                );
            }
            Control::Segments(items, on) => {
                let hair = blend(theme.background, theme.text, HAIR);
                canvas.ringed((from, to), (top, tall), (radius, ring), (hair, theme.inset));
                let edges = segment_edges(self, items, from, scale);
                let inner = tall - size(4.0, scale);
                for (index, (item, (left, right))) in items.iter().zip(edges).enumerate() {
                    let y = top + (2.0 * scale) as i32;
                    let hovered = lit && part == Some(Part::Pick(index));
                    let color = match () {
                        _ if index == *on => {
                            let strong = blend(theme.raised, theme.text, 0x26);
                            canvas.ringed(
                                (left, right),
                                (y, inner),
                                (4.0 * scale, ring),
                                (strong, theme.raised),
                            );
                            theme.text
                        }
                        _ if hovered => {
                            let fill =
                                blend(theme.inset, theme.text, crate::draw::base::FILL_HOVER);
                            canvas.round((left, right), y, inner, 4.0 * scale, fill);
                            theme.text
                        }
                        _ => theme.muted,
                    };
                    let text_top = Face::Body.centered(top, tall, scale);
                    self.write(
                        canvas,
                        scale,
                        Face::Body,
                        item,
                        (left + CONTROL_PAD * scale, text_top),
                        color,
                    );
                }
            }
            Control::Mark(on) => {
                let (sign, color) = match on {
                    true => (Icon::Check, theme.success),
                    false => (Icon::Warning, theme.warning),
                };
                let at = (from, Size::S16.top(top, tall, scale));
                self.icons.draw(canvas, scale, sign, Size::S16, at, color);
            }
            _ => {}
        }
    }
}
