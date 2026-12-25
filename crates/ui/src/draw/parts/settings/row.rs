//! Строки раздела экрана настроек: группы, пояснения, карточки и строки с управлением в рамке.
//! Находит, что в них под указателем, и рисует их.

use super::{Rows, SettingsSpot, is_visible};
use crate::draw::{
    FILL_HOVER, Face, FieldLayout, HAIRLINE_ALPHA, Icon, InputView, Rect, Size,
    canvas::blend,
    parts::{
        FieldState, Painter,
        field::FieldBorder,
        settings::{
            layout::{SettingRowLayout, SettingsColumns, card_grid, setting_row_layouts},
            view::{
                CARD_GAP, CONTROL, CONTROL_PAD, Control, ROW_PAD, RowPart, STEPPER, SWITCH,
                SettingRow, SettingsPart, SettingsView, VALUE_MIN,
            },
        },
    },
};

/// Левый и правый край управления, прижатого к `right`.
pub(super) fn control_edges(painter: &Painter, control: &Control, right: f32) -> (f32, f32) {
    let padding = painter.scaled(CONTROL_PAD);
    let width = match control {
        Control::Toggle(_) | Control::Tile(_) => painter.scaled(SWITCH.0),
        Control::Value(value) => {
            (painter.width(Face::Body, value) + 2.0 * padding).max(painter.scaled(VALUE_MIN))
        }
        Control::Button(label) => painter.width(Face::Strong, label) + 2.0 * padding,
        Control::Stepper(..) => painter.scaled(STEPPER),
        Control::StatusIcon(_) => painter.style.scale.icon(Size::S16),
        Control::Segments(items, _) => {
            let items: f32 = (items.iter())
                .map(|item| painter.width(Face::Body, item) + 2.0 * padding)
                .sum();
            items + painter.scaled(4.0)
        }
        _ => 0.0,
    };

    (right - width, right)
}

/// Левый и правый край каждого сегмента, если управление начинается от `left`.
pub(super) fn segment_edges(painter: &Painter, items: &[String], left: f32) -> Vec<(f32, f32)> {
    let padding = painter.scaled(CONTROL_PAD);
    let mut next_left = left + painter.scaled(2.0);
    (items.iter())
        .map(|item| {
            let width = painter.width(Face::Body, item) + 2.0 * padding;
            next_left += width;
            (next_left - width, next_left)
        })
        .collect()
}

/// Место поля значения между `left` и `right` с верхом `top`; `surface` - цвет поверхности под ним.
fn value_field_layout(
    painter: &Painter,
    (left, right, top): (f32, f32, i32),
    surface: u32,
) -> FieldLayout {
    let padding = painter.scaled(CONTROL_PAD);

    FieldLayout {
        rect: Rect {
            left,
            top,
            width: right - left,
            height: painter.style.scale.size(CONTROL),
        },
        text: (left + padding, (right - left - 2.0 * padding).max(0.0)),
        face: Face::Body,
        frame: Some(FieldBorder {
            radius: 6.0,
            surface_color: surface,
        }),
    }
}

/// Места частей строки: её края, верх и высота, левый край подписи, края управления и его верх.
struct RowParts {
    row_left: f32,
    row_width: f32,
    row_top: i32,
    row_height: usize,
    label_left: f32,
    control_left: f32,
    control_right: f32,
    control_top: i32,
}

fn row_parts(
    painter: &Painter,
    frame: SettingsColumns,
    control: &Control,
    (top, layout): (f32, &SettingRowLayout),
) -> RowParts {
    let row_top = top as i32;
    let row_height = layout.height as usize;
    let (row_left, row_width) = (frame.left + layout.left, layout.width);
    let label_left = row_left + painter.scaled(ROW_PAD);
    let content_right = row_left + row_width - painter.scaled(ROW_PAD);
    let (control_left, control_right) = control_edges(painter, control, content_right);
    let control_top = row_top + (row_height as i32 - painter.style.scale.size(CONTROL) as i32) / 2;

    RowParts {
        row_left,
        row_width,
        row_top,
        row_height,
        label_left,
        control_left,
        control_right,
        control_top,
    }
}

/// Место поля значения строки `index`, считая от угла колонки строк `rows`.
pub(super) fn value_field<A>(
    painter: &Painter,
    frame: SettingsColumns,
    (rows, first_index, scroll_top): Rows<A>,
    index: usize,
) -> Option<FieldLayout> {
    let (layouts, _) = setting_row_layouts(rows, frame.column, painter.style.scale.ui);
    let position = index.checked_sub(first_index)?;
    let (row, layout) = rows.get(position).zip(layouts.get(position))?;
    let Control::Value(_) = row.control else {
        return None;
    };
    let parts = row_parts(
        painter,
        frame,
        &row.control,
        (layout.top - scroll_top, layout),
    );
    let surface = painter.style.theme.background;

    Some(value_field_layout(
        painter,
        (parts.control_left, parts.control_right, parts.control_top),
        surface,
    ))
}

/// Что под точкой `at` колонки строк `rows`.
pub(super) fn row_spot_at<A>(
    painter: &Painter,
    frame: SettingsColumns,
    (rows, first_index, scroll_top): Rows<A>,
    at: (f64, f64),
) -> Option<SettingsSpot> {
    let ui = painter.style.scale.ui;
    let (layouts, _) = setting_row_layouts(rows, frame.column, ui);
    let row_spot =
        |index, segment_index| Some(SettingsSpot::Spot(SettingsPart::Row(index, segment_index)));
    for (position, (row, layout)) in rows.iter().zip(&layouts).enumerate().rev() {
        let index = first_index + position;
        let top = layout.top - scroll_top;
        match &row.control {
            Control::Group | Control::Note => {}
            Control::Cards(cards, _) => {
                let (per_row, (width, height)) = card_grid(cards, frame.column, ui);
                let gap = CARD_GAP * ui;
                for card_index in (0..cards.len()).rev() {
                    let card_left = frame.left + (card_index % per_row) as f32 * (width + gap);
                    let card_top = top + (card_index / per_row) as f32 * (height + gap);
                    let layout = Rect {
                        left: card_left,
                        top: card_top as i32,
                        width,
                        height: height as usize,
                    };
                    if layout.contains(at) {
                        return row_spot(index, Some(RowPart::Pick(card_index)));
                    }
                }
            }
            control => {
                let parts = row_parts(painter, frame, control, (top, layout));
                let control_height = painter.style.scale.size(CONTROL);
                if let Control::Value(_) = control {
                    let field = value_field_layout(
                        painter,
                        (parts.control_left, parts.control_right, parts.control_top),
                        0,
                    );
                    if field.rect.contains(at) {
                        return Some(SettingsSpot::Field(index));
                    }
                }
                match control {
                    Control::Stepper(_, disabled) => {
                        let button_width = (parts.control_right - parts.control_left) / 2.0;
                        for (button_index, segment_index) in
                            [RowPart::Less, RowPart::More].into_iter().enumerate().rev()
                        {
                            let layout = Rect {
                                left: parts.control_left + button_index as f32 * button_width,
                                top: parts.control_top,
                                width: button_width,
                                height: control_height,
                            };
                            if layout.contains(at) {
                                return match disabled[button_index] {
                                    true => None,
                                    false => row_spot(index, Some(segment_index)),
                                };
                            }
                        }
                    }
                    Control::Segments(items, _) => {
                        let segments = segment_edges(painter, items, parts.control_left);
                        for (segment_index, (left, right)) in segments.into_iter().enumerate().rev()
                        {
                            let layout = Rect {
                                left,
                                top: parts.control_top,
                                width: right - left,
                                height: control_height,
                            };
                            if layout.contains(at) {
                                return row_spot(index, Some(RowPart::Pick(segment_index)));
                            }
                        }
                    }
                    _ => {
                        let layout = Rect {
                            left: parts.row_left,
                            top: parts.row_top,
                            width: parts.row_width,
                            height: parts.row_height,
                        };
                        if layout.contains(at) {
                            return row_spot(index, None);
                        }
                    }
                }
            }
        }
    }

    None
}

/// Рисует строки `rows` с номерами от `first_index`, прокрученные на `scroll_top`, в колонке
/// высотой `height`.
pub(super) fn rows<A>(
    painter: &mut Painter,
    (frame, height): (SettingsColumns, usize),
    (form, (rows, first_index, scroll_top)): (&SettingsView<A>, Rows<A>),
    hovered: Option<SettingsSpot>,
) {
    let theme = painter.style.theme;
    let ui = painter.style.scale.ui;
    let (layouts, _) = setting_row_layouts(rows, frame.column, ui);
    let mut frame_start: Option<f32> = None;
    for layout in &layouts {
        let top = layout.top - scroll_top;
        if let Some((is_first, is_last)) = layout.frame_edges {
            if is_first {
                frame_start = Some(top);
            }
            if is_last && let Some(frame_top) = frame_start.take() {
                let edges = (frame.left, frame.left + layout.width);
                let frame_height = (top + layout.height - frame_top).round() as usize;
                let border_color = blend(theme.background, theme.text, 0x26);
                painter.bordered_rect(
                    edges,
                    (frame_top.round() as i32, frame_height),
                    (10.0 * ui, ui.max(1.0)),
                    (border_color, theme.background),
                );
            }
        }
    }
    for (position, (row, layout)) in rows.iter().zip(&layouts).enumerate() {
        let index = first_index + position;
        if !is_visible(layout, scroll_top, height) {
            continue;
        }
        let top = layout.top - scroll_top;
        let is_focused = form.focused() == Some(index);
        let hovered_part = match hovered {
            Some(SettingsSpot::Spot(SettingsPart::Row(hovered_index, hovered_part)))
                if hovered_index == index =>
            {
                Some(hovered_part)
            }
            Some(SettingsSpot::Field(hovered_index)) if hovered_index == index => Some(None),
            _ => None,
        };
        let is_field_hovered = hovered == Some(SettingsSpot::Field(index));
        let editing = form.editing.filter(|_| is_focused);
        paint_row(
            painter,
            frame,
            (index, row, top, layout),
            (is_focused, hovered_part, editing, is_field_hovered),
        );
    }
}

fn paint_row<A>(
    painter: &mut Painter,
    frame: SettingsColumns,
    (_, row, top, layout): (usize, &SettingRow<A>, f32, &SettingRowLayout),
    (is_selected, hovered_part, edited_input, is_field_hovered): (
        bool,
        Option<Option<RowPart>>,
        Option<InputView>,
        bool,
    ),
) {
    let theme = painter.style.theme;
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let is_hovered = hovered_part.is_some();
    match &row.control {
        Control::Group => {
            let row_top = top as i32;
            let row_left = frame.left;
            let label_width =
                painter.write(Face::Strong, &row.label, (row_left, row_top), theme.text);
            if !row.caption.is_empty() {
                let at = (row_left + label_width + 8.0 * ui, row_top + ui as i32);
                let max_width = frame.column - label_width - 8.0 * ui;
                let caption = (painter.fonts).fit(Face::Caption, &row.caption, max_width, scale);
                painter.out.text(&caption, at, theme.dim);
            }
        }
        Control::Note => {
            let at = (
                frame.left,
                scale.centered(Face::Caption, top as i32, layout.height as usize),
            );
            let note = (painter.fonts).fit(Face::Caption, &row.label, frame.column, scale);
            painter.out.text(&note, at, theme.dim);
        }
        Control::Cards(cards, selected) => {
            let (per_row, (width, height)) = card_grid(cards, frame.column, ui);
            let gap = CARD_GAP * ui;
            for (card_index, card) in cards.iter().enumerate() {
                let card_left = frame.left + (card_index % per_row) as f32 * (width + gap);
                let card_top = top + (card_index / per_row) as f32 * (height + gap);
                let is_card_hovered = hovered_part == Some(Some(RowPart::Pick(card_index)));
                let is_focused = is_selected && card_index == *selected;
                super::card::paint_card(
                    painter,
                    card,
                    (card_left, card_top, width, height),
                    (card_index == *selected, is_card_hovered, is_focused),
                );
            }
        }
        control => {
            let RowParts {
                row_left,
                row_width,
                row_top,
                row_height,
                label_left,
                control_left,
                control_right,
                control_top,
            } = row_parts(painter, frame, control, (top, layout));
            let line_height = scale.size(1.0);
            let content_right = row_left + row_width - ROW_PAD * ui;
            if layout.frame_edges.is_some_and(|(first, _)| !first) {
                let line_color = blend(theme.background, theme.text, HAIRLINE_ALPHA);
                painter.out.fill(
                    (label_left, content_right),
                    row_top,
                    line_height,
                    line_color,
                );
            }
            if layout.frame_edges.is_none() && is_hovered {
                let fill = blend(theme.background, theme.text, FILL_HOVER);
                painter.out.round(
                    (row_left, row_left + row_width),
                    (row_top, row_height),
                    6.0 * ui,
                    fill,
                );
            }
            let max_width = (control_left - label_left - 16.0 * ui).max(0.0);
            let label = painter.fonts.fit(Face::Body, &row.label, max_width, scale);
            let at = (label_left, scale.centered(Face::Body, row_top, row_height));
            painter.out.text(&label, at, theme.text);
            let label_width = label.width();
            let caption_max_width = max_width - label_width - 8.0 * ui;
            if !row.caption.is_empty() && caption_max_width > 0.0 {
                let caption =
                    painter
                        .fonts
                        .fit(Face::Caption, &row.caption, caption_max_width, scale);
                let at = (
                    label_left + label_width + 8.0 * ui,
                    scale.centered(Face::Caption, row_top, row_height),
                );
                painter.out.text(&caption, at, theme.dim);
            }
            if let Control::Value(value) = control {
                let layout = value_field_layout(
                    painter,
                    (control_left, control_right, control_top),
                    theme.background,
                );
                let input = edited_input.unwrap_or(InputView {
                    text: value,
                    caret: None,
                    selection: None,
                    preedit: None,
                });
                let state = FieldState {
                    focus: is_selected,
                    hovered: is_field_hovered,
                    is_error: false,
                };
                return painter.field(layout, input, state);
            }
            paint_control(
                painter,
                control,
                (control_left, control_right, control_top),
                (is_selected, is_hovered, hovered_part.flatten()),
            );
        }
    }
}

/// Рисует управление строки между `left` и `right` с верхом `top`: `is_selected` - строка выбрана
/// клавишами, `is_hovered` - она под указателем, `hovered_part` - какая её часть под указателем.
pub(super) fn paint_control(
    painter: &mut Painter,
    control: &Control,
    (left, right, top): (f32, f32, i32),
    (is_selected, is_hovered, hovered_part): (bool, bool, Option<RowPart>),
) {
    let theme = painter.style.theme;
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let height = scale.size(CONTROL);
    let border = ui.max(1.0);
    let padding = CONTROL_PAD * ui;
    let radius = 6.0 * ui;
    if is_selected
        && !matches!(
            control,
            Control::Toggle(_) | Control::Tile(_) | Control::StatusIcon(_)
        )
    {
        let rect = Rect {
            left,
            top,
            width: right - left,
            height,
        };
        painter.focus_ring(rect, radius, theme.background);
    }
    let border_color = theme.control;
    match control {
        Control::Toggle(is_on) | Control::Tile(is_on) => {
            let (switch_width, switch_height) = (SWITCH.0 * ui, scale.size(SWITCH.1));
            let switch_top = top + (height as i32 - switch_height as i32) / 2;
            if is_selected {
                let rect = Rect {
                    left,
                    top: switch_top,
                    width: switch_width,
                    height: switch_height,
                };
                painter.focus_ring(rect, switch_height as f32 / 2.0, theme.background);
            }
            let (track_color, knob_color) = match is_on {
                true => (theme.accent, theme.background),
                false => (
                    theme.inset,
                    if is_hovered { theme.text } else { theme.muted },
                ),
            };
            let switch_border_color = if *is_on {
                theme.accent
            } else if is_hovered {
                theme.dim
            } else {
                theme.control
            };
            painter.bordered_rect(
                (left, left + switch_width),
                (switch_top, switch_height),
                (switch_height as f32 / 2.0, border),
                (switch_border_color, track_color),
            );
            let inset = scale.size(3.0);
            let knob_height = switch_height - 2 * inset;
            let knob_size = knob_height as f32;
            let knob_left = match is_on {
                true => left + switch_width - inset as f32 - knob_size,
                false => left + inset as f32,
            };
            painter.out.round(
                (knob_left, knob_left + knob_size),
                (switch_top + inset as i32, knob_height),
                knob_size / 2.0,
                knob_color,
            );
        }
        Control::Button(label) => {
            let fill = if is_hovered {
                painter.raised_hover()
            } else {
                theme.raised
            };
            painter.bordered_rect(
                (left, right),
                (top, height),
                (radius, border),
                (border_color, fill),
            );
            let text_top = scale.centered(Face::Strong, top, height);
            painter.write(Face::Strong, label, (left + padding, text_top), theme.text);
        }
        Control::Stepper(value, disabled) => {
            painter.bordered_rect(
                (left, right),
                (top, height),
                (radius, border),
                (border_color, theme.inset),
            );
            let center = (left + right) / 2.0;
            let button_width = (right - left) / 2.0;
            let steps = [(Icon::Minus, RowPart::Less), (Icon::Plus, RowPart::More)];
            for (index, (icon, button_part)) in steps.into_iter().enumerate() {
                let button_left = left + index as f32 * button_width;
                let is_button_hovered = is_hovered && hovered_part == Some(button_part);
                if is_button_hovered {
                    let fill = blend(theme.inset, theme.text, FILL_HOVER);
                    painter.out.round(
                        (
                            button_left + 2.0 * ui,
                            button_left + button_width - 2.0 * ui,
                        ),
                        (top + 2 * border as i32, height - 4 * border as usize),
                        4.0 * ui,
                        fill,
                    );
                }
                let icon_left = if index == 0 {
                    button_left + 6.0 * ui
                } else {
                    right - 6.0 * ui - scale.icon(Size::S16)
                };
                let color = match () {
                    _ if disabled[index] => theme.disabled,
                    _ if is_button_hovered => theme.text,
                    _ => theme.dim,
                };
                painter.icon(icon, Size::S16, (icon_left, top, height), color);
            }
            let value_width = painter.width(Face::Mono, value);
            let text_top = scale.centered(Face::Mono, top, height);
            painter.write(
                Face::Mono,
                value,
                (center - value_width / 2.0, text_top),
                theme.text,
            );
        }
        Control::Segments(items, chosen_index) => {
            let segments_border_color = blend(theme.background, theme.text, HAIRLINE_ALPHA);
            painter.bordered_rect(
                (left, right),
                (top, height),
                (radius, border),
                (segments_border_color, theme.inset),
            );
            let segments = segment_edges(painter, items, left);
            let segment_inset = scale.size(2.0);
            let segment_height = height - 2 * segment_inset;
            for (index, (item, (segment_left, segment_right))) in
                items.iter().zip(segments).enumerate()
            {
                let segment_top = top + segment_inset as i32;
                let is_segment_hovered = is_hovered && hovered_part == Some(RowPart::Pick(index));
                let color = match () {
                    _ if index == *chosen_index => {
                        let chosen_border_color = blend(theme.raised, theme.text, 0x26);
                        painter.bordered_rect(
                            (segment_left, segment_right),
                            (segment_top, segment_height),
                            (4.0 * ui, border),
                            (chosen_border_color, theme.raised),
                        );
                        theme.text
                    }
                    _ if is_segment_hovered => {
                        let fill = blend(theme.inset, theme.text, FILL_HOVER);
                        painter.out.round(
                            (segment_left, segment_right),
                            (segment_top, segment_height),
                            4.0 * ui,
                            fill,
                        );
                        theme.text
                    }
                    _ => theme.muted,
                };
                let text_top = scale.centered(Face::Body, top, height);
                painter.write(
                    Face::Body,
                    item,
                    (segment_left + CONTROL_PAD * ui, text_top),
                    color,
                );
            }
        }
        Control::StatusIcon(is_on) => {
            let (icon, color) = match is_on {
                true => (Icon::Check, theme.success),
                false => (Icon::Warning, theme.warning),
            };
            painter.icon(icon, Size::S16, (left, top, height), color);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts, Item};

    /// Скруглённые прямоугольники управления `control`: верх и высота.
    fn rounds(control: &Control, scale: f32) -> Vec<(i32, usize)> {
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let mut style = DEFAULT_STYLE.clone();
        style.scale.ui = scale;
        let mut painter = Painter {
            out: &mut out,
            style: &style,
            fonts: &fonts,
        };
        paint_control(
            &mut painter,
            control,
            (10.0, 300.0, 10),
            (false, false, None),
        );
        let items = out.items().iter().filter_map(|item| match item {
            Item::Round { top, height, .. } => Some((*top, *height)),
            _ => None,
        });

        items.collect()
    }

    /// Ручка стоит посередине дорожки, а выбранный сегмент - посередине рамки при любом масштабе.
    #[test]
    fn inner_parts_are_centered_at_any_scale() {
        let controls = [
            Control::Toggle(true),
            Control::Segments(vec!["а".into(), "б".into()], 0),
        ];
        for control in controls {
            for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
                let rounds = rounds(&control, scale);
                let (outer, inner) = (rounds[0], rounds[2]);
                let top_gap = inner.0 - outer.0;
                let bottom_gap = outer.0 + outer.1 as i32 - inner.0 - inner.1 as i32;
                assert_eq!(top_gap, bottom_gap, "{scale}");
            }
        }
    }
}
