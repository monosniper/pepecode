//! Строки раздела экрана настроек: группы, пояснения, карточки, строки с контролом в рамке.

use super::{Rows, SettingsSpot, shown};
use crate::draw::{
    FILL_HOVER, Face, FieldLayout, HAIRLINE_ALPHA, Icon, InputView, Rect, Size,
    canvas::blend,
    parts::{
        FieldState, Painter,
        field::FieldBorder,
        settings::{
            layout::{SettingRowLayout, SettingsColumns, grid, setting_row_layouts},
            view::{
                CARD_GAP, CONTROL, CONTROL_PAD, Control, ROW_PAD, RowPart, STEPPER, SWITCH,
                SettingRow, SettingsPart, SettingsView, VALUE_MIN,
            },
        },
    },
};

/// Края контрола строки у правого края `right`.
pub(super) fn control_edges(painter: &Painter, control: &Control, right: f32) -> (f32, f32) {
    let pad = painter.scaled(CONTROL_PAD);
    let width = match control {
        Control::Toggle(_) | Control::Tile(_) => painter.scaled(SWITCH.0),
        Control::Value(value) => {
            (painter.width(Face::Body, value) + 2.0 * pad).max(painter.scaled(VALUE_MIN))
        }
        Control::Button(label) => painter.width(Face::Strong, label) + 2.0 * pad,
        Control::Stepper(..) => painter.scaled(STEPPER),
        Control::StatusIcon(_) => painter.style.scale.icon(Size::S16),
        Control::Segments(items, _) => {
            let items: f32 = (items.iter())
                .map(|item| painter.width(Face::Body, item) + 2.0 * pad)
                .sum();
            items + painter.scaled(4.0)
        }
        _ => 0.0,
    };

    (right - width, right)
}

/// Края сегментов от левого края контрола `left`.
pub(super) fn segment_edges(painter: &Painter, items: &[String], left: f32) -> Vec<(f32, f32)> {
    let pad = painter.scaled(CONTROL_PAD);
    let mut x = left + painter.scaled(2.0);
    (items.iter())
        .map(|item| {
            let width = painter.width(Face::Body, item) + 2.0 * pad;
            x += width;
            (x - width, x)
        })
        .collect()
}

/// Поле значения строки между `from` и `to` с верхом `top` на поверхности `under`.
fn value_field_layout(
    painter: &Painter,
    (from, to, top): (f32, f32, i32),
    under: u32,
) -> FieldLayout {
    let pad = painter.scaled(CONTROL_PAD);

    FieldLayout {
        rect: Rect {
            left: from,
            top,
            width: to - from,
            height: painter.style.scale.size(CONTROL),
        },
        text: (from + pad, (to - from - 2.0 * pad).max(0.0)),
        face: Face::Body,
        frame: Some(FieldBorder {
            radius: 6.0,
            surface_color: under,
        }),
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

fn edges(
    painter: &Painter,
    frame: SettingsColumns,
    control: &Control,
    (top, place): (f32, &SettingRowLayout),
) -> Edges {
    let y = top as i32;
    let tall = place.height as usize;
    let (x, wide) = (frame.left + place.left, place.width);
    let left = x + painter.scaled(ROW_PAD);
    let right = x + wide - painter.scaled(ROW_PAD);
    let (from, to) = control_edges(painter, control, right);
    let control_top = y + (tall as i32 - painter.style.scale.size(CONTROL) as i32) / 2;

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
    painter: &Painter,
    frame: SettingsColumns,
    (rows, first, shift): Rows<A>,
    index: usize,
) -> Option<FieldLayout> {
    let (placed, _) = setting_row_layouts(rows, frame.column, painter.style.scale.ui);
    let at = index.checked_sub(first)?;
    let (row, place) = rows.get(at).zip(placed.get(at))?;
    let Control::Value(_) = row.control else {
        return None;
    };
    let edges = edges(painter, frame, &row.control, (place.top - shift, place));
    let under = painter.style.theme.background;

    Some(value_field_layout(
        painter,
        (edges.from, edges.to, edges.control_top),
        under,
    ))
}

/// Что под точкой `at` колонки строк `rows`.
pub(super) fn under<A>(
    painter: &Painter,
    frame: SettingsColumns,
    (rows, first, shift): Rows<A>,
    at: (f64, f64),
) -> Option<SettingsSpot> {
    let ui = painter.style.scale.ui;
    let (placed, _) = setting_row_layouts(rows, frame.column, ui);
    let spot = |index, part| Some(SettingsSpot::Spot(SettingsPart::Row(index, part)));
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
                        return spot(index, Some(RowPart::Pick(card)));
                    }
                }
            }
            control => {
                let edges = edges(painter, frame, control, (top, place));
                let high = painter.style.scale.size(CONTROL);
                if let Control::Value(_) = control {
                    let field =
                        value_field_layout(painter, (edges.from, edges.to, edges.control_top), 0);
                    if field.rect.contains(at) {
                        return Some(SettingsSpot::Field(index));
                    }
                }
                match control {
                    Control::Stepper(_, off) => {
                        let half = (edges.to - edges.from) / 2.0;
                        for (step, part) in
                            [RowPart::Less, RowPart::More].into_iter().enumerate().rev()
                        {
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
                        let segments = segment_edges(painter, items, edges.from);
                        for (part, (left, right)) in segments.into_iter().enumerate().rev() {
                            let place = Rect {
                                left,
                                top: edges.control_top,
                                width: right - left,
                                height: high,
                            };
                            if place.contains(at) {
                                return spot(index, Some(RowPart::Pick(part)));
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
    painter: &mut Painter,
    (frame, height): (SettingsColumns, usize),
    (form, (rows, first, shift)): (&SettingsView<A>, Rows<A>),
    hovered: Option<SettingsSpot>,
) {
    let theme = painter.style.theme;
    let ui = painter.style.scale.ui;
    let (placed, _) = setting_row_layouts(rows, frame.column, ui);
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
                painter.bordered_rect(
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
        let selected = index == form.selected;
        let part = match hovered {
            Some(SettingsSpot::Spot(SettingsPart::Row(at, part))) if at == index => Some(part),
            Some(SettingsSpot::Field(at)) if at == index => Some(None),
            _ => None,
        };
        let field = hovered == Some(SettingsSpot::Field(index));
        let editing = form.editing.filter(|_| selected);
        paint_row(
            painter,
            frame,
            (index, row, top, place),
            (selected, part, editing, field),
        );
    }
}

fn paint_row<A>(
    painter: &mut Painter,
    frame: SettingsColumns,
    (_, row, top, place): (usize, &SettingRow<A>, f32, &SettingRowLayout),
    (is_selected, part, editing, field): (bool, Option<Option<RowPart>>, Option<InputView>, bool),
) {
    let theme = painter.style.theme;
    let (ui, sc) = (painter.style.scale.ui, painter.style.scale);
    let hovered_spot = part.is_some();
    match &row.control {
        Control::Group => {
            let y = top as i32;
            let x = frame.left;
            let wide = painter.write(Face::Strong, &row.label, (x, y), theme.text);
            if !row.caption.is_empty() {
                let at = (x + wide + 8.0 * ui, y + ui as i32);
                painter.write(Face::Caption, &row.caption, at, theme.dim);
            }
        }
        Control::Note => {
            let at = (
                frame.left,
                sc.centered(Face::Caption, top as i32, place.height as usize),
            );
            painter.write(Face::Caption, &row.label, at, theme.dim);
        }
        Control::Cards(cards, selected) => {
            let (per, (width, height)) = grid(cards, frame.column, ui);
            let gap = CARD_GAP * ui;
            for (at, card) in cards.iter().enumerate() {
                let x = frame.left + (at % per) as f32 * (width + gap);
                let y = top + (at / per) as f32 * (height + gap);
                let hovered = part == Some(Some(RowPart::Pick(at)));
                let focus = is_selected && at == *selected;
                super::card::card(
                    painter,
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
            } = edges(painter, frame, control, (top, place));
            let hair = sc.size(1.0);
            let right = x + wide - ROW_PAD * ui;
            if place.framed.is_some_and(|(first, _)| !first) {
                let line = blend(theme.background, theme.text, HAIRLINE_ALPHA);
                painter.out.fill((left, right), y, hair, line);
            }
            if place.framed.is_none() && hovered_spot {
                let fill = blend(theme.background, theme.text, FILL_HOVER);
                painter.out.round((x, x + wide), (y, tall), 6.0 * ui, fill);
            }
            let room = (from - left - 16.0 * ui).max(0.0);
            let label = painter.fonts.fit(Face::Body, &row.label, room, sc);
            let at = (left, sc.centered(Face::Body, y, tall));
            painter.out.text(&label, at, theme.text);
            let used = label.width();
            let rest = room - used - 8.0 * ui;
            if !row.caption.is_empty() && rest > 0.0 {
                let caption = painter.fonts.fit(Face::Caption, &row.caption, rest, sc);
                let at = (left + used + 8.0 * ui, sc.centered(Face::Caption, y, tall));
                painter.out.text(&caption, at, theme.dim);
            }
            if let Control::Value(value) = control {
                let spot = value_field_layout(painter, (from, to, control_top), theme.background);
                let input = editing.unwrap_or(InputView {
                    text: value,
                    caret: None,
                    selection: None,
                });
                let style = FieldState {
                    focus: is_selected,
                    hovered: field,
                    is_error: false,
                };
                return painter.field(spot, input, style);
            }
            paint_control(
                painter,
                control,
                (from, to, control_top),
                (is_selected, hovered_spot, part.flatten()),
            );
        }
    }
}

/// Контрол строки между `from` и `to` с верхом `top`; `selected` - выбран клавишами, `hovered_spot` - под
/// указателем строка, `part` - её часть.
pub(super) fn paint_control(
    painter: &mut Painter,
    control: &Control,
    (from, to, top): (f32, f32, i32),
    (selected, hovered_spot, part): (bool, bool, Option<RowPart>),
) {
    let theme = painter.style.theme;
    let (ui, sc) = (painter.style.scale.ui, painter.style.scale);
    let tall = sc.size(CONTROL);
    let ring = ui.max(1.0);
    let pad = CONTROL_PAD * ui;
    let radius = 6.0 * ui;
    if selected
        && !matches!(
            control,
            Control::Toggle(_) | Control::Tile(_) | Control::StatusIcon(_)
        )
    {
        let rect = Rect {
            left: from,
            top,
            width: to - from,
            height: tall,
        };
        painter.focus_ring(rect, radius, theme.background);
    }
    let edge = theme.control;
    match control {
        Control::Toggle(on) | Control::Tile(on) => {
            let (wide, high) = (SWITCH.0 * ui, sc.size(SWITCH.1));
            let y = top + (tall as i32 - high as i32) / 2;
            if selected {
                let rect = Rect {
                    left: from,
                    top: y,
                    width: wide,
                    height: high,
                };
                painter.focus_ring(rect, high as f32 / 2.0, theme.background);
            }
            let (track, knob) = match on {
                true => (theme.accent, theme.background),
                false => (
                    theme.inset,
                    if hovered_spot {
                        theme.text
                    } else {
                        theme.muted
                    },
                ),
            };
            let border = if *on {
                theme.accent
            } else if hovered_spot {
                theme.dim
            } else {
                theme.control
            };
            painter.bordered_rect(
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
            painter.out.round(
                (x, x + dot),
                (y + (3.0 * ui) as i32, dot as usize),
                dot / 2.0,
                knob,
            );
        }
        Control::Button(label) => {
            let fill = if hovered_spot {
                painter.raised_hover()
            } else {
                theme.raised
            };
            painter.bordered_rect((from, to), (top, tall), (radius, ring), (edge, fill));
            let text_top = sc.centered(Face::Strong, top, tall);
            painter.write(Face::Strong, label, (from + pad, text_top), theme.text);
        }
        Control::Stepper(value, off) => {
            painter.bordered_rect((from, to), (top, tall), (radius, ring), (edge, theme.inset));
            let middle = (from + to) / 2.0;
            let half = (to - from) / 2.0;
            let steps = [(Icon::Minus, RowPart::Less), (Icon::Plus, RowPart::More)];
            for (index, (sign, step)) in steps.into_iter().enumerate() {
                let x = from + index as f32 * half;
                let hovered = hovered_spot && part == Some(step);
                if hovered {
                    let fill = blend(theme.inset, theme.text, FILL_HOVER);
                    painter.out.round(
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
                painter.icon(sign, Size::S16, (side, top, tall), color);
            }
            let wide = painter.width(Face::Mono, value);
            let text_top = sc.centered(Face::Mono, top, tall);
            painter.write(
                Face::Mono,
                value,
                (middle - wide / 2.0, text_top),
                theme.text,
            );
        }
        Control::Segments(items, on) => {
            let hair = blend(theme.background, theme.text, HAIRLINE_ALPHA);
            painter.bordered_rect((from, to), (top, tall), (radius, ring), (hair, theme.inset));
            let edges = segment_edges(painter, items, from);
            let inner = tall - sc.size(4.0);
            for (index, (item, (left, right))) in items.iter().zip(edges).enumerate() {
                let y = top + (2.0 * ui) as i32;
                let hovered = hovered_spot && part == Some(RowPart::Pick(index));
                let color = match () {
                    _ if index == *on => {
                        let strong = blend(theme.raised, theme.text, 0x26);
                        painter.bordered_rect(
                            (left, right),
                            (y, inner),
                            (4.0 * ui, ring),
                            (strong, theme.raised),
                        );
                        theme.text
                    }
                    _ if hovered => {
                        let fill = blend(theme.inset, theme.text, FILL_HOVER);
                        painter.out.round((left, right), (y, inner), 4.0 * ui, fill);
                        theme.text
                    }
                    _ => theme.muted,
                };
                let text_top = sc.centered(Face::Body, top, tall);
                painter.write(Face::Body, item, (left + CONTROL_PAD * ui, text_top), color);
            }
        }
        Control::StatusIcon(on) => {
            let (icon, color) = match on {
                true => (Icon::Check, theme.success),
                false => (Icon::Warning, theme.warning),
            };
            painter.icon(icon, Size::S16, (from, top, tall), color);
        }
        _ => {}
    }
}
