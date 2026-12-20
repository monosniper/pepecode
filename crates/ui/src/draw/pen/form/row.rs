//! Строки раздела экрана настроек: группы, пояснения, карточки, строки с контролом в рамке.

use super::{FormSpot, Rows, shown};
use crate::draw::pen::form::view::HAIR;
use crate::draw::{
    FILL_HOVER, Face, FieldSpot, Icon, Input, Rect, Size,
    canvas::blend,
    pen::{
        FieldLook, Pen,
        field::Frame as FieldFrame,
        form::{
            layout::{Frame, RowPlacement, grid, plan},
            view::{
                CARD_GAP, CONTROL, CONTROL_PAD, Control, Field, Form, Part, ROW_PAD, STEPPER,
                SWITCH, Spot, VALUE_MIN,
            },
        },
    },
};

/// Края контрола строки у правого края `right`.
pub(super) fn control_edges(pen: &Pen, control: &Control, right: f32) -> (f32, f32) {
    let pad = pen.ui(CONTROL_PAD);
    let width = match control {
        Control::Toggle(_) | Control::Tile(_) => pen.ui(SWITCH.0),
        Control::Value(value) => (pen.width(Face::Body, value) + 2.0 * pad).max(pen.ui(VALUE_MIN)),
        Control::Button(label) => pen.width(Face::Strong, label) + 2.0 * pad,
        Control::Stepper(..) => pen.ui(STEPPER),
        Control::Mark(_) => pen.look.scale.icon(Size::S16),
        Control::Segments(items, _) => {
            let items: f32 = (items.iter())
                .map(|item| pen.width(Face::Body, item) + 2.0 * pad)
                .sum();
            items + pen.ui(4.0)
        }
        _ => 0.0,
    };

    (right - width, right)
}

/// Края сегментов от левого края контрола `left`.
pub(super) fn segment_edges(pen: &Pen, items: &[String], left: f32) -> Vec<(f32, f32)> {
    let pad = pen.ui(CONTROL_PAD);
    let mut x = left + pen.ui(2.0);
    (items.iter())
        .map(|item| {
            let width = pen.width(Face::Body, item) + 2.0 * pad;
            x += width;
            (x - width, x)
        })
        .collect()
}

/// Поле значения строки между `from` и `to` с верхом `top` на поверхности `under`.
fn value_spot(pen: &Pen, (from, to, top): (f32, f32, i32), under: u32) -> FieldSpot {
    let pad = pen.ui(CONTROL_PAD);

    FieldSpot {
        rect: Rect {
            left: from,
            top,
            width: to - from,
            height: pen.look.scale.size(CONTROL),
        },
        text: (from + pad, (to - from - 2.0 * pad).max(0.0)),
        face: Face::Body,
        frame: Some(FieldFrame { radius: 6.0, under }),
    }
}

/// Края строки и контрола строки `place`, сдвинутой на `shift`: левый и правый край строки, её
/// верх и высота, края контрола и его верх.
struct Edges {
    x: f32,
    wide: f32,
    y: i32,
    tall: usize,
    left: f32,
    from: f32,
    to: f32,
    control_top: i32,
}

fn edges(pen: &Pen, frame: Frame, control: &Control, (top, place): (f32, &RowPlacement)) -> Edges {
    let y = top as i32;
    let tall = place.height as usize;
    let (x, wide) = (frame.left + place.left, place.width);
    let left = x + pen.ui(ROW_PAD);
    let right = x + wide - pen.ui(ROW_PAD);
    let (from, to) = control_edges(pen, control, right);
    let control_top = y + (tall as i32 - pen.look.scale.size(CONTROL) as i32) / 2;

    Edges {
        x,
        wide,
        y,
        tall,
        left,
        from,
        to,
        control_top,
    }
}

/// Поле значения строки `index` в точках колонки строк `rows`.
pub(super) fn field<A>(
    pen: &Pen,
    frame: Frame,
    (rows, first, shift): Rows<A>,
    index: usize,
) -> Option<FieldSpot> {
    let (placed, _) = plan(rows, frame.column, pen.look.scale.ui);
    let at = index.checked_sub(first)?;
    let (row, place) = rows.get(at).zip(placed.get(at))?;
    let Control::Value(_) = row.control else {
        return None;
    };
    let edges = edges(pen, frame, &row.control, (place.top - shift, place));
    let under = pen.look.theme.background;

    Some(value_spot(
        pen,
        (edges.from, edges.to, edges.control_top),
        under,
    ))
}

/// Что под точкой `at` колонки строк `rows`.
pub(super) fn under<A>(
    pen: &Pen,
    frame: Frame,
    (rows, first, shift): Rows<A>,
    at: (f64, f64),
) -> Option<FormSpot> {
    let ui = pen.look.scale.ui;
    let (placed, _) = plan(rows, frame.column, ui);
    let spot = |index, part| Some(FormSpot::Spot(Spot::Row(index, part)));
    for (at_row, (row, place)) in rows.iter().zip(&placed).enumerate().rev() {
        let index = first + at_row;
        let top = place.top - shift;
        match &row.control {
            Control::Group | Control::Note => {}
            Control::Cards(cards, _) => {
                let (per, (width, height)) = grid(cards, frame.column, ui);
                let gap = CARD_GAP * ui;
                for card in (0..cards.len()).rev() {
                    let x = frame.left + (card % per) as f32 * (width + gap);
                    let y = top + (card / per) as f32 * (height + gap);
                    let place = Rect {
                        left: x,
                        top: y as i32,
                        width,
                        height: height as usize,
                    };
                    if place.contains(at) {
                        return spot(index, Some(Part::Pick(card)));
                    }
                }
            }
            control => {
                let edges = edges(pen, frame, control, (top, place));
                let high = pen.look.scale.size(CONTROL);
                if let Control::Value(_) = control {
                    let field = value_spot(pen, (edges.from, edges.to, edges.control_top), 0);
                    if field.rect.contains(at) {
                        return Some(FormSpot::Field(index));
                    }
                }
                match control {
                    Control::Stepper(_, off) => {
                        let half = (edges.to - edges.from) / 2.0;
                        for (step, part) in [Part::Less, Part::More].into_iter().enumerate().rev() {
                            let place = Rect {
                                left: edges.from + step as f32 * half,
                                top: edges.control_top,
                                width: half,
                                height: high,
                            };
                            if place.contains(at) {
                                return match off[step] {
                                    true => None,
                                    false => spot(index, Some(part)),
                                };
                            }
                        }
                    }
                    Control::Segments(items, _) => {
                        let segments = segment_edges(pen, items, edges.from);
                        for (part, (left, right)) in segments.into_iter().enumerate().rev() {
                            let place = Rect {
                                left,
                                top: edges.control_top,
                                width: right - left,
                                height: high,
                            };
                            if place.contains(at) {
                                return spot(index, Some(Part::Pick(part)));
                            }
                        }
                    }
                    _ => {
                        let place = Rect {
                            left: edges.x,
                            top: edges.y,
                            width: edges.wide,
                            height: edges.tall,
                        };
                        if place.contains(at) {
                            return spot(index, None);
                        }
                    }
                }
            }
        }
    }

    None
}

/// Рисует строки `rows` с номерами от `first`, сдвинутые вверх на `shift`, в колонке высотой
/// `height`.
pub(super) fn rows<A>(
    pen: &mut Pen,
    (frame, height): (Frame, usize),
    (form, (rows, first, shift)): (&Form<A>, Rows<A>),
    lit: Option<FormSpot>,
) {
    let theme = pen.look.theme;
    let ui = pen.look.scale.ui;
    let (placed, _) = plan(rows, frame.column, ui);
    let mut boxed: Option<f32> = None;
    for place in &placed {
        let top = place.top - shift;
        if let Some((first, last)) = place.framed {
            if first {
                boxed = Some(top);
            }
            if last && let Some(from) = boxed.take() {
                let edges = (frame.left, frame.left + place.width);
                let tall = (top + place.height - from).round() as usize;
                let hair = blend(theme.background, theme.text, 0x26);
                pen.ringed(
                    edges,
                    (from.round() as i32, tall),
                    (10.0 * ui, ui.max(1.0)),
                    (hair, theme.background),
                );
            }
        }
    }
    for (at, (row, place)) in rows.iter().zip(&placed).enumerate() {
        let index = first + at;
        if !shown(place, shift, height) {
            continue;
        }
        let top = place.top - shift;
        let picked = index == form.picked;
        let part = match lit {
            Some(FormSpot::Spot(Spot::Row(at, part))) if at == index => Some(part),
            Some(FormSpot::Field(at)) if at == index => Some(None),
            _ => None,
        };
        let field = lit == Some(FormSpot::Field(index));
        let editing = form.editing.filter(|_| picked);
        paint_row(
            pen,
            frame,
            (index, row, top, place),
            (picked, part, editing, field),
        );
    }
}

fn paint_row<A>(
    pen: &mut Pen,
    frame: Frame,
    (_, row, top, place): (usize, &Field<A>, f32, &RowPlacement),
    (picked, part, editing, field): (bool, Option<Option<Part>>, Option<Input>, bool),
) {
    let theme = pen.look.theme;
    let (ui, sc) = (pen.look.scale.ui, pen.look.scale);
    let lit = part.is_some();
    match &row.control {
        Control::Group => {
            let y = top as i32;
            let x = frame.left;
            let wide = pen.write(Face::Strong, &row.label, (x, y), theme.text);
            if !row.caption.is_empty() {
                let at = (x + wide + 8.0 * ui, y + ui as i32);
                pen.write(Face::Caption, &row.caption, at, theme.dim);
            }
        }
        Control::Note => {
            let at = (
                frame.left,
                sc.centered(Face::Caption, top as i32, place.height as usize),
            );
            pen.write(Face::Caption, &row.label, at, theme.dim);
        }
        Control::Cards(cards, selected) => {
            let (per, (width, height)) = grid(cards, frame.column, ui);
            let gap = CARD_GAP * ui;
            for (at, card) in cards.iter().enumerate() {
                let x = frame.left + (at % per) as f32 * (width + gap);
                let y = top + (at / per) as f32 * (height + gap);
                let hovered = part == Some(Some(Part::Pick(at)));
                let focus = picked && at == *selected;
                super::card::card(
                    pen,
                    card,
                    (x, y, width, height),
                    (at == *selected, hovered, focus),
                );
            }
        }
        control => {
            let Edges {
                x,
                wide,
                y,
                tall,
                left,
                from,
                to,
                control_top,
            } = edges(pen, frame, control, (top, place));
            let hair = sc.size(1.0);
            let right = x + wide - ROW_PAD * ui;
            if place.framed.is_some_and(|(first, _)| !first) {
                let line = blend(theme.background, theme.text, HAIR);
                pen.out.fill((left, right), y, hair, line);
            }
            if place.framed.is_none() && lit {
                let fill = blend(theme.background, theme.text, FILL_HOVER);
                pen.out.round((x, x + wide), (y, tall), 6.0 * ui, fill);
            }
            let room = (from - left - 16.0 * ui).max(0.0);
            let label = pen.fonts.fit(Face::Body, &row.label, room, sc);
            let at = (left, sc.centered(Face::Body, y, tall));
            pen.out.text(&label, at, theme.text);
            let used = label.width();
            let rest = room - used - 8.0 * ui;
            if !row.caption.is_empty() && rest > 0.0 {
                let caption = pen.fonts.fit(Face::Caption, &row.caption, rest, sc);
                let at = (left + used + 8.0 * ui, sc.centered(Face::Caption, y, tall));
                pen.out.text(&caption, at, theme.dim);
            }
            if let Control::Value(value) = control {
                let spot = value_spot(pen, (from, to, control_top), theme.background);
                let input = editing.unwrap_or(Input {
                    text: value,
                    caret: None,
                    selection: None,
                });
                let look = FieldLook {
                    focus: picked,
                    lit: field,
                    error: false,
                };
                return pen.field(spot, input, look);
            }
            paint_control(
                pen,
                control,
                (from, to, control_top),
                (picked, lit, part.flatten()),
            );
        }
    }
}

/// Контрол строки между `from` и `to` с верхом `top`; `picked` - выбран клавишами, `lit` - под
/// указателем строка, `part` - её часть.
pub(super) fn paint_control(
    pen: &mut Pen,
    control: &Control,
    (from, to, top): (f32, f32, i32),
    (picked, lit, part): (bool, bool, Option<Part>),
) {
    let theme = pen.look.theme;
    let (ui, sc) = (pen.look.scale.ui, pen.look.scale);
    let tall = sc.size(CONTROL);
    let ring = ui.max(1.0);
    let pad = CONTROL_PAD * ui;
    let radius = 6.0 * ui;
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
        pen.focus_ring(rect, radius, theme.background);
    }
    let edge = theme.control;
    match control {
        Control::Toggle(on) | Control::Tile(on) => {
            let (wide, high) = (SWITCH.0 * ui, sc.size(SWITCH.1));
            let y = top + (tall as i32 - high as i32) / 2;
            if picked {
                let rect = Rect {
                    left: from,
                    top: y,
                    width: wide,
                    height: high,
                };
                pen.focus_ring(rect, high as f32 / 2.0, theme.background);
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
            pen.ringed(
                (from, from + wide),
                (y, high),
                (high as f32 / 2.0, ring),
                (border, track),
            );
            let dot = high as f32 - 6.0 * ui;
            let x = match on {
                true => from + wide - 3.0 * ui - dot,
                false => from + 3.0 * ui,
            };
            pen.out.round(
                (x, x + dot),
                (y + (3.0 * ui) as i32, dot as usize),
                dot / 2.0,
                knob,
            );
        }
        Control::Button(label) => {
            let fill = if lit {
                pen.raised_hover()
            } else {
                theme.raised
            };
            pen.ringed((from, to), (top, tall), (radius, ring), (edge, fill));
            let text_top = sc.centered(Face::Strong, top, tall);
            pen.write(Face::Strong, label, (from + pad, text_top), theme.text);
        }
        Control::Stepper(value, off) => {
            pen.ringed((from, to), (top, tall), (radius, ring), (edge, theme.inset));
            let middle = (from + to) / 2.0;
            let half = (to - from) / 2.0;
            let steps = [(Icon::Minus, Part::Less), (Icon::Plus, Part::More)];
            for (index, (sign, step)) in steps.into_iter().enumerate() {
                let x = from + index as f32 * half;
                let hovered = lit && part == Some(step);
                if hovered {
                    let fill = blend(theme.inset, theme.text, FILL_HOVER);
                    pen.out.round(
                        (x + 2.0 * ui, x + half - 2.0 * ui),
                        (top + 2 * ring as i32, tall - 4 * ring as usize),
                        4.0 * ui,
                        fill,
                    );
                }
                let side = if index == 0 {
                    x + 6.0 * ui
                } else {
                    to - 6.0 * ui - sc.icon(Size::S16)
                };
                let color = match () {
                    _ if off[index] => theme.disabled,
                    _ if hovered => theme.text,
                    _ => theme.dim,
                };
                pen.icon(sign, Size::S16, (side, top, tall), color);
            }
            let wide = pen.width(Face::Mono, value);
            let text_top = sc.centered(Face::Mono, top, tall);
            pen.write(
                Face::Mono,
                value,
                (middle - wide / 2.0, text_top),
                theme.text,
            );
        }
        Control::Segments(items, on) => {
            let hair = blend(theme.background, theme.text, HAIR);
            pen.ringed((from, to), (top, tall), (radius, ring), (hair, theme.inset));
            let edges = segment_edges(pen, items, from);
            let inner = tall - sc.size(4.0);
            for (index, (item, (left, right))) in items.iter().zip(edges).enumerate() {
                let y = top + (2.0 * ui) as i32;
                let hovered = lit && part == Some(Part::Pick(index));
                let color = match () {
                    _ if index == *on => {
                        let strong = blend(theme.raised, theme.text, 0x26);
                        pen.ringed(
                            (left, right),
                            (y, inner),
                            (4.0 * ui, ring),
                            (strong, theme.raised),
                        );
                        theme.text
                    }
                    _ if hovered => {
                        let fill = blend(theme.inset, theme.text, FILL_HOVER);
                        pen.out.round((left, right), (y, inner), 4.0 * ui, fill);
                        theme.text
                    }
                    _ => theme.muted,
                };
                let text_top = sc.centered(Face::Body, top, tall);
                pen.write(Face::Body, item, (left + CONTROL_PAD * ui, text_top), color);
            }
        }
        Control::Mark(on) => {
            let (sign, color) = match on {
                true => (Icon::Check, theme.success),
                false => (Icon::Warning, theme.warning),
            };
            pen.icon(sign, Size::S16, (from, top, tall), color);
        }
        _ => {}
    }
}
