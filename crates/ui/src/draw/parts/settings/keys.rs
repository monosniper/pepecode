//! Вкладка "Клавиши": закреплённый верх с полем поиска, поиском по нажатию, сегментами и кнопкой
//! "Сбросить все", под ним - действия группами с плашками и кнопками, а поверх - окошко записи.

pub(crate) mod view;

use super::{
    SettingsSpot,
    row::{control_edges, paint_control, segment_edges},
};
use crate::{
    draw::{
        ChipState, FILL_HOVER, FILL_SELECTED, Face, FieldLayout, Fit, Icon, InputView, PixelRect,
        Rect, Size,
        canvas::blend,
        parts::{
            FieldState, GhostButton, KEY_CHIP_HEIGHT, KeyChip, Painter,
            button::narrowed,
            field::FieldBorder,
            settings::{
                keys::view::{
                    BUTTON, BUTTONS, CHIP_GAP, EMPTY_TOP, KeyLineView, KeyRow, KeySearch, KeySpot,
                    KeysView, SEARCH, SEARCH_GAP, SEARCH_PAD, SEGMENTS_GAP, column_edges,
                    header_height, line_rows,
                },
                layout::SettingsColumns,
                view::{
                    BODY_TOP, CONTROL, Control, ROW_PAD, RowPart, SETTING_ROW_HEIGHT, SettingsPart,
                },
            },
        },
    },
    text::{UiText, t},
};

pub(crate) mod popup;

use popup::{anchor, paint_popup};

/// Доля строки между краем и кнопками, больше которой не занимают плашки.
const MAX_CHIPS_SHARE: f32 = 0.66;

/// Номер строки списка, к которой относится место.
fn line_index(spot: KeySpot) -> Option<usize> {
    match spot {
        KeySpot::Row(line)
        | KeySpot::Problem(line)
        | KeySpot::Chip(line, _)
        | KeySpot::Remove(line, _)
        | KeySpot::Add(line)
        | KeySpot::Reset(line) => Some(line),
        _ => None,
    }
}

/// Раскладка закреплённого верха: поле, переключатель поиска по нажатию, ряд сегментов, кнопка
/// "Сбросить все".
struct KeysHeader {
    field: FieldLayout,
    toggle: Rect,
    segments: Vec<(f32, f32)>,
    segments_top: i32,
    segments_left: f32,
    segments_right: f32,
    reset: Rect,
}

fn header_layout(
    painter: &Painter,
    frame: SettingsColumns,
    view: &KeysView,
    body: usize,
) -> KeysHeader {
    let theme = &painter.style.theme;
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let (left, width) = column_edges(frame, ui);
    let top = body as i32 + (BODY_TOP * ui) as i32;
    let field_height = scale.size(SEARCH);
    let rect = Rect {
        left,
        top,
        width: (width - (SEARCH + SEARCH_GAP) * ui).max(0.0),
        height: field_height,
    };
    let padding = SEARCH_PAD * ui;
    let icon_width = scale.icon(Size::S16);
    let text_left = left + padding + icon_width + 8.0 * ui;
    let field = FieldLayout {
        rect,
        text: (text_left, (rect.right() - padding - text_left).max(0.0)),
        face: Face::Body,
        frame: Some(FieldBorder {
            radius: 6.0,
            surface_color: theme.background,
        }),
    };
    let toggle = Rect {
        left: left + width - SEARCH * ui,
        top,
        width: SEARCH * ui,
        height: field_height,
    };
    let segments_top = top + field_height as i32 + (SEGMENTS_GAP * ui) as i32;
    let segments = Control::Segments(view.segments.clone(), view.segment);
    let (segments_left, segments_right) = control_edges(painter, &segments, left);
    let (segments_left, segments_right) =
        (left, left + (segments_right - segments_left).min(width));
    let segment_height = scale.size(CONTROL);
    let label = t(UiText::ResetAll);
    let reset_width = painter.labeled_width(Face::Body, label);
    // В узком окне кнопка уступает место переключателю.
    let reset_left = (left + width - reset_width).max(segments_right + 8.0 * ui);
    let reset = Rect {
        left: reset_left,
        top: segments_top,
        width: (left + width - reset_left).max(0.0),
        height: segment_height,
    };

    KeysHeader {
        field,
        toggle,
        segments: segment_edges(painter, &view.segments, (segments_left, segments_right)),
        segments_top,
        segments_left,
        segments_right,
        reset,
    }
}

/// Раскладка строки действия: ширины плашек и места кнопок.
struct KeyRowLayout {
    rect: Rect,
    widths: Vec<f32>,
    chip_top: i32,
    buttons_left: f32,
    /// Левый край первой плашки.
    chips_left: f32,
}

fn key_row_layout(
    painter: &Painter,
    row: &KeyRow,
    (left, width): (f32, f32),
    row_top: f32,
) -> KeyRowLayout {
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let top = row_top as i32;
    let height = scale.size(SETTING_ROW_HEIGHT);
    let right = left + width - ROW_PAD * ui;
    let buttons_left = right - BUTTONS * ui;
    let widths: Vec<f32> = (row.chips.iter())
        .map(|chip| {
            let measured = KeyChip {
                label: &chip.label,
                state: chip.state,
                at: (0.0, 0),
                surface: 0,
                hovered: false,
                remove_hovered: false,
                removable: true,
                max_width: f32::INFINITY,
            };
            measured.width(painter)
        })
        .collect();
    let gap = CHIP_GAP * ui;
    // Имени действия остаётся не меньше трети строки.
    let room = (buttons_left - left - ROW_PAD * ui) * MAX_CHIPS_SHARE;
    let widths = narrowed(widths, room - gap * row.chips.len() as f32);
    let chips_width: f32 = widths.iter().map(|width| width + gap).sum();
    let chip_top = top + (height as i32 - scale.size(KEY_CHIP_HEIGHT) as i32) / 2;

    KeyRowLayout {
        rect: Rect {
            left,
            top,
            width,
            height,
        },
        widths,
        chip_top,
        buttons_left,
        chips_left: buttons_left - chips_width,
    }
}

/// Что во вкладке под точкой `at` экрана настроек: поле поиска, закреплённый верх или строка
/// списка.
pub(super) fn under(
    painter: &Painter,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    (width, height): (f32, usize),
    at: (f64, f64),
) -> Option<SettingsSpot> {
    let body = frame.body as usize;
    if header_layout(painter, frame, view, body)
        .field
        .rect
        .contains(at)
    {
        return Some(SettingsSpot::Field(0));
    }
    let _ = width;
    key_spot_at(painter, frame, (view, scroll), height, at)
        .map(|spot| SettingsSpot::Spot(SettingsPart::Keys(spot)))
}

/// Место поля поиска, в точках экрана настроек.
pub(super) fn search_field(
    painter: &Painter,
    frame: SettingsColumns,
    view: &KeysView,
) -> FieldLayout {
    header_layout(painter, frame, view, frame.body as usize).field
}

fn key_spot_at(
    painter: &Painter,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    height: usize,
    at: (f64, f64),
) -> Option<KeySpot> {
    let ui = painter.style.scale.ui;
    let body = frame.body as usize;
    let header = header_layout(painter, frame, view, body);
    if header.toggle.contains(at) {
        return Some(KeySpot::ByPress);
    }
    if header.reset.contains(at) && view.can_reset {
        return Some(KeySpot::ResetAll);
    }
    let segment_height = painter.style.scale.size(CONTROL);
    for (index, (left, right)) in header.segments.iter().enumerate() {
        let rect = Rect {
            left: *left,
            top: header.segments_top,
            width: right - left,
            height: segment_height,
        };
        if rect.contains(at) {
            return Some(KeySpot::Segment(index));
        }
    }
    let list_top = body + header_height(ui) as usize;
    if at.1 < list_top as f64 || at.1 >= height as f64 {
        return None;
    }
    let at = (at.0, at.1 - list_top as f64);
    let (left, width) = column_edges(frame, ui);
    let (rows, _) = line_rows(view, ui);
    for (index, (line, &(line_top, _))) in view.lines.iter().zip(&rows).enumerate() {
        let KeyLineView::Act(row) = line else {
            continue;
        };
        let row_top = line_top - scroll;
        let layout = key_row_layout(painter, row, (left, width), row_top);
        if !layout.rect.contains(at) {
            continue;
        }
        let gap = CHIP_GAP * ui;
        let row_height = painter.style.scale.size(SETTING_ROW_HEIGHT);
        let button = |left: f32| Rect {
            left,
            top: layout.chip_top,
            width: BUTTON * ui,
            height: painter.style.scale.size(BUTTON),
        };
        // Кнопки видны у выбранной строки и у той, что под указателем, а здесь она под указателем.
        if button(layout.buttons_left).contains(at) {
            return Some(KeySpot::Add(index));
        }
        if row.is_changed && button(layout.buttons_left + (BUTTON + 4.0) * ui).contains(at) {
            return Some(KeySpot::Reset(index));
        }
        let mut chip_left = layout.chips_left;
        for (chip_index, (chip_view, width)) in row.chips.iter().zip(&layout.widths).enumerate() {
            let chip = KeyChip {
                label: &chip_view.label,
                state: chip_view.state,
                at: (chip_left, layout.chip_top),
                surface: 0,
                hovered: false,
                remove_hovered: false,
                removable: true,
                max_width: *width,
            };
            if chip
                .remove_button(painter)
                .is_some_and(|rect| rect.contains(at))
            {
                return Some(KeySpot::Remove(index, chip_index));
            }
            let chip_rect = Rect {
                left: chip_left,
                top: layout.chip_top,
                width: *width,
                height: painter.style.scale.size(KEY_CHIP_HEIGHT),
            };
            if chip_rect.contains(at) {
                return Some(KeySpot::Chip(index, chip_index));
            }
            chip_left += width + gap;
        }

        if row.problem.is_some() {
            let name_left = left + ROW_PAD * ui;
            let problem_width = 6.0 * ui + painter.style.scale.icon(Size::S16);
            let max_width = (layout.chips_left - name_left - problem_width - 8.0 * ui).max(0.0);
            let name = (Face::Body, &*row.name);
            let name_width = painter.fitted_width(name, max_width, Fit::CutEnd);
            let icon = Rect {
                left: name_left + name_width + 6.0 * ui,
                top: painter
                    .style
                    .scale
                    .icon_top(Size::S16, row_top as i32, row_height),
                width: painter.style.scale.icon(Size::S16),
                height: painter.style.scale.size(16.0),
            };
            if icon.contains(at) {
                return Some(KeySpot::Problem(index));
            }
        }
        return Some(KeySpot::Row(index));
    }

    None
}

/// Рисует вкладку на экране настроек размера `(width, height)`; `hovered` - что под указателем.
pub(super) fn paint(
    painter: &mut Painter,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    (width, height): (usize, usize),
    hovered: Option<SettingsSpot>,
) {
    let ui = painter.style.scale.ui;
    let body = frame.body as usize;
    let top_height = header_height(ui) as usize;
    let hovered_key = match hovered {
        Some(SettingsSpot::Spot(SettingsPart::Keys(spot))) => Some(spot),
        _ => None,
    };
    let is_field_hovered = hovered == Some(SettingsSpot::Field(0));
    let list = PixelRect {
        left: 0,
        top: body + top_height,
        width,
        height: height.saturating_sub(body + top_height),
    };
    painter.viewport(list, |painter| {
        paint_list(painter, frame, (view, scroll), list.height, hovered_key)
    });
    let header = PixelRect {
        left: 0,
        top: body,
        width,
        height: top_height,
    };
    painter.part(header, |painter| {
        paint_header(painter, frame, view, (hovered_key, is_field_hovered))
    });
    let border_top = (body + top_height) as i32 - painter.style.scale.size(1.0) as i32;
    let border_color = painter.style.theme.hair;
    painter.out.fill(
        (frame.nav, width as f32),
        border_top,
        painter.style.scale.size(1.0),
        border_color,
    );
}

/// Рисует окошко записи сочетания поверх всего экрана размера `(width, height)`.
pub(super) fn paint_record_popup(
    painter: &mut Painter,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    (width, height): (usize, usize),
    hovered: Option<SettingsSpot>,
) {
    let hovered_key = match hovered {
        Some(SettingsSpot::Spot(SettingsPart::Keys(spot))) => Some(spot),
        _ => None,
    };
    let body = frame.body as usize;
    if let (Some(popup), Some(at)) = (&view.popup, anchor(painter, frame, (view, scroll), body)) {
        paint_popup(painter, popup, at, (width as f32, height), hovered_key);
    }
}

fn paint_header(
    painter: &mut Painter,
    frame: SettingsColumns,
    view: &KeysView,
    (hovered_spot, is_field_hovered): (Option<KeySpot>, bool),
) {
    let theme = painter.style.theme;
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let header = header_layout(painter, frame, view, 0);
    let (input, focus) = match &view.search {
        KeySearch::Text {
            text,
            caret,
            selection,
            preedit,
        } => (
            InputView {
                text,
                caret: *caret,
                selection: *selection,
                preedit: *preedit,
            },
            caret.is_some(),
        ),
        KeySearch::Press(_) => (
            InputView {
                text: "",
                caret: None,
                selection: None,
                preedit: None,
            },
            true,
        ),
    };
    let field = header.field;
    let state = FieldState {
        focus,
        hovered: is_field_hovered,
        is_error: false,
    };
    painter.field(field, input, state);
    let (field_top, field_height) = (field.rect.top, field.rect.height);
    let padding = SEARCH_PAD * ui;
    painter.icon(
        Icon::Search,
        Size::S16,
        (field.rect.left + padding, field_top, field_height),
        theme.dim,
    );
    let text_left = field.text.0;
    let placeholder = match &view.search {
        KeySearch::Text { text, .. } if text.is_empty() => Some(t(UiText::FindAct)),
        KeySearch::Press(None) => Some(t(UiText::PressShortcut)),
        _ => None,
    };
    if let Some(placeholder) = placeholder {
        let edges = (text_left, text_left + field.text.1);
        let row = (edges, field_top, field_height);
        painter.write_row((Face::Body, placeholder), row, Fit::CutEnd, theme.dim);
    }
    if let KeySearch::Press(Some(label)) = &view.search {
        let chip_top = field_top + (field_height as i32 - scale.size(KEY_CHIP_HEIGHT) as i32) / 2;
        let chip = KeyChip {
            label,
            state: ChipState::Normal,
            at: (text_left - 4.0 * ui, chip_top),
            surface: theme.background,
            hovered: false,
            remove_hovered: false,
            removable: false,
            max_width: field.text.1,
        };
        chip.paint(painter);
    }
    let toggle = GhostButton {
        rect: header.toggle,
        radius: 6.0,
        surface: theme.background,
        hovered: hovered_spot == Some(KeySpot::ByPress),
        is_on: view.searches_by_key_press,
        disabled: false,
    };
    painter.icon_button((Icon::Keyboard, theme.dim), toggle);
    let segments = Control::Segments(view.segments.clone(), view.segment);
    let hovered_segment =
        (0..view.segments.len()).find(|&index| hovered_spot == Some(KeySpot::Segment(index)));
    let state = (
        false,
        hovered_segment.is_some(),
        hovered_segment.map(RowPart::Pick),
    );
    paint_control(
        painter,
        &segments,
        (
            header.segments_left,
            header.segments_right,
            header.segments_top,
        ),
        state,
    );
    let reset = GhostButton {
        rect: header.reset,
        radius: 4.0,
        surface: theme.background,
        hovered: hovered_spot == Some(KeySpot::ResetAll) && view.can_reset,
        is_on: false,
        disabled: !view.can_reset,
    };
    let icon = (Icon::RotateCcw, t(UiText::ResetAll), Face::Body);
    painter.labeled_button(icon, reset, theme.muted);
}

fn paint_list(
    painter: &mut Painter,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    height: usize,
    hovered_spot: Option<KeySpot>,
) {
    let theme = painter.style.theme;
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let (left, width) = column_edges(frame, ui);
    let (rows, _) = line_rows(view, ui);
    if rows.is_empty() {
        let line_top = ((EMPTY_TOP * ui) - scroll) as i32;
        painter.list_empty(
            (
                (left, left + width),
                line_top,
                scale.size(SETTING_ROW_HEIGHT),
            ),
            &view.empty,
        );
    }
    let hovered_line = hovered_spot.and_then(line_index);
    for (index, (line, &(line_top, line_height))) in view.lines.iter().zip(&rows).enumerate() {
        let line_y = line_top - scroll;
        let is_visible = line_y + line_height >= 0.0 && line_y <= height as f32;
        match line {
            KeyLineView::Group { name, context } if is_visible => {
                let line_y = line_y as i32;
                let right = left + width;
                let name_row = ((left, right), line_y, scale.line(Face::Strong));
                let name = (Face::Strong, &**name);
                let name_width = painter.write_row(name, name_row, Fit::CutEnd, theme.text);
                let context_row = (
                    (left + name_width + 8.0 * ui, right),
                    line_y + ui as i32,
                    scale.line(Face::Caption),
                );
                let context = (Face::Caption, &**context);
                painter.write_row(context, context_row, Fit::CutEnd, theme.dim);
            }
            KeyLineView::Group { .. } => {}
            KeyLineView::Act(row) if is_visible => {
                let state = (view.selected == Some(index), hovered_line == Some(index));
                paint_row(
                    painter,
                    (index, (left, width), line_y),
                    (row, state),
                    hovered_spot,
                );
            }
            KeyLineView::Act(_) => {}
        }
    }
}

fn paint_row(
    painter: &mut Painter,
    (index, (left, width), row_top): (usize, (f32, f32), f32),
    (row, (is_selected, is_hovered)): (&KeyRow, (bool, bool)),
    hovered_key: Option<KeySpot>,
) {
    let theme = painter.style.theme;
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let layout = key_row_layout(painter, row, (left, width), row_top);
    let (top, height) = (layout.rect.top, layout.rect.height);
    let fill = match (is_selected, is_hovered) {
        (true, _) => Some(blend(theme.background, theme.text, FILL_SELECTED)),
        (false, true) => Some(blend(theme.background, theme.text, FILL_HOVER)),
        _ => None,
    };
    if let Some(fill) = fill {
        painter
            .out
            .round((left, left + width), (top, height), 4.0 * ui, fill);
    }
    let surface = fill.unwrap_or(theme.background);
    let hovered_chip = match hovered_key {
        Some(KeySpot::Chip(line, chip) | KeySpot::Remove(line, chip)) => Some((line, chip)),
        _ => None,
    };
    let name_left = left + ROW_PAD * ui;
    let mut chip_left = layout.chips_left;
    let problem_width = match row.problem {
        Some(_) => 6.0 * ui + scale.icon(Size::S16),
        None => 0.0,
    };
    let max_width = (chip_left - name_left - problem_width - 8.0 * ui).max(0.0);
    let color = if row.is_changed {
        theme.accent
    } else {
        theme.text
    };
    let name_width = painter.write_marked(
        ((Face::Body, &row.name), &row.letters),
        ((name_left, name_left + max_width), top, height),
        Fit::CutEnd,
        color,
    );
    if row.problem.is_some() {
        let icon_place = (
            name_left + name_width + 6.0 * ui,
            scale.icon_top(Size::S16, top, height),
        );
        painter
            .out
            .icon(Icon::Warning, Size::S16, icon_place, theme.warning);
    }
    let gap = CHIP_GAP * ui;
    for (chip_index, (chip, width)) in row.chips.iter().zip(&layout.widths).enumerate() {
        let key_chip = KeyChip {
            label: &chip.label,
            state: chip.state,
            at: (chip_left, layout.chip_top),
            surface,
            hovered: hovered_chip == Some((index, chip_index)),
            remove_hovered: hovered_key == Some(KeySpot::Remove(index, chip_index)),
            removable: true,
            max_width: *width,
        };
        key_chip.paint(painter);
        chip_left += width + gap;
    }
    if is_selected || is_hovered {
        let button = |painter: &mut Painter, left: f32, (icon, spot): (Icon, KeySpot)| {
            let ghost = GhostButton {
                rect: Rect {
                    left,
                    top: layout.chip_top,
                    width: BUTTON * ui,
                    height: scale.size(BUTTON),
                },
                radius: 4.0,
                surface,
                hovered: hovered_key == Some(spot),
                is_on: false,
                disabled: false,
            };
            painter.icon_button((icon, theme.dim), ghost);
        };
        button(
            painter,
            layout.buttons_left,
            (Icon::Plus, KeySpot::Add(index)),
        );
        if row.is_changed {
            let reset = (Icon::RotateCcw, KeySpot::Reset(index));
            button(painter, layout.buttons_left + (BUTTON + 4.0) * ui, reset);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{
        DEFAULT_STYLE, DrawList, Fonts, Item, parts::settings::keys::view::KeyChipView,
    };

    #[test]
    fn warning_of_a_long_name_is_not_under_the_chips() {
        let row = KeyRow {
            name: "очень длинное имя действия ".repeat(5),
            letters: Vec::new(),
            is_changed: false,
            problem: Some("занято".into()),
            chips: vec![KeyChipView {
                label: "Ctrl+Alt+K".into(),
                state: ChipState::Normal,
                tooltip: None,
            }],
        };
        let (mut out, fonts) = (DrawList::default(), Fonts::new());
        let mut painter = Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let columns = (20.0, 500.0);
        let chips_left = key_row_layout(&painter, &row, columns, 0.0).chips_left;
        paint_row(
            &mut painter,
            (0, columns, 0.0),
            (&row, (false, false)),
            None,
        );
        let mut icons = out.items().iter().filter_map(|item| match item {
            Item::Icon {
                icon: Icon::Warning,
                at,
                ..
            } => Some(at.0),
            _ => None,
        });
        assert!(icons.next().unwrap() + Size::S16.width(1.0) <= chips_left);
    }
}
