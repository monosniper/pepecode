//! Вкладка "Клавиши": закреплённый верх (поле поиска, поиск по нажатию, сегменты, "Сбросить
//! все"), действия группами с плашками и кнопками строки, окошко записи.

pub(crate) mod view;

use super::{
    SettingsSpot,
    row::{control_edges, paint_control, segment_edges},
};
use crate::{
    draw::{
        ChipState, FILL_HOVER, FILL_SELECTED, Face, FieldLayout, Icon, InputView, PixelRect, Rect,
        Size,
        canvas::blend,
        parts::{
            FieldState, GhostButton, KEY_CHIP_HEIGHT, KeyChip, Painter,
            field::FieldBorder,
            settings::{
                keys::view::{
                    BUTTON, BUTTONS, CHIP_GAP, EMPTY_TOP, KeyLineView, KeyRow, KeySearch, KeySpot,
                    KeysView, SEARCH, SEARCH_GAP, SEARCH_PAD, SEGMENTS_GAP, column, pinned, plan,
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

/// Строка списка, к которой относится место.
fn line_of(spot: KeySpot) -> Option<usize> {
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

/// Места закреплённого верха: поле, переключатель, ряд сегментов, "Сбросить все".
struct KeysHeader {
    field: FieldLayout,
    toggle: Rect,
    segments: Vec<(f32, f32)>,
    row: i32,
    from: f32,
    to: f32,
    reset: Rect,
}

fn top(painter: &Painter, frame: SettingsColumns, view: &KeysView, body: usize) -> KeysHeader {
    let theme = &painter.style.theme;
    let (ui, sc) = (painter.style.scale.ui, painter.style.scale);
    let (left, wide) = column(frame, ui);
    let top = body as i32 + (BODY_TOP * ui) as i32;
    let tall = sc.size(SEARCH);
    let rect = Rect {
        left,
        top,
        width: (wide - (SEARCH + SEARCH_GAP) * ui).max(0.0),
        height: tall,
    };
    let pad = SEARCH_PAD * ui;
    let icon = sc.icon(Size::S16);
    let text_left = left + pad + icon + 8.0 * ui;
    let field = FieldLayout {
        rect,
        text: (text_left, (rect.right() - pad - text_left).max(0.0)),
        face: Face::Body,
        frame: Some(FieldBorder {
            radius: 6.0,
            surface_color: theme.background,
        }),
    };
    let toggle = Rect {
        left: left + wide - SEARCH * ui,
        top,
        width: SEARCH * ui,
        height: tall,
    };
    let row = top + tall as i32 + (SEGMENTS_GAP * ui) as i32;
    let segments = Control::Segments(view.segments.clone(), view.segment);
    let (from, to) = control_edges(painter, &segments, left);
    let (from, to) = (left, left + (to - from));
    let high = sc.size(CONTROL);
    let label = t(UiText::ResetAll);
    let wide_reset = painter.labeled_width(Face::Body, label);
    let reset = Rect {
        left: left + wide - wide_reset,
        top: row,
        width: wide_reset,
        height: high,
    };

    KeysHeader {
        field,
        toggle,
        segments: segment_edges(painter, &view.segments, from),
        row,
        from,
        to,
        reset,
    }
}

/// Места строки действия с верхом `y`: ширины плашек, кнопки строки.
struct KeyRowLayout {
    rect: Rect,
    widths: Vec<f32>,
    chip_top: i32,
    buttons: f32,
    /// Левый край первой плашки.
    first: f32,
}

fn key_row_layout(
    painter: &Painter,
    row: &KeyRow,
    (left, wide): (f32, f32),
    y: f32,
) -> KeyRowLayout {
    let (ui, sc) = (painter.style.scale.ui, painter.style.scale);
    let top = y as i32;
    let tall = sc.size(SETTING_ROW_HEIGHT);
    let right = left + wide - ROW_PAD * ui;
    let buttons = right - BUTTONS * ui;
    let widths: Vec<f32> = (row.chips.iter())
        .map(|chip| {
            let shown = KeyChip {
                label: &chip.label,
                state: chip.state,
                at: (0.0, 0),
                surface: 0,
                hovered: false,
                remove_hovered: false,
                removable: true,
            };
            shown.width(painter)
        })
        .collect();
    let gap = CHIP_GAP * ui;
    let chips: f32 = widths.iter().map(|width| width + gap).sum();
    let chip_top = top + (tall as i32 - sc.size(KEY_CHIP_HEIGHT) as i32) / 2;

    KeyRowLayout {
        rect: Rect {
            left,
            top,
            width: wide,
            height: tall,
        },
        widths,
        chip_top,
        buttons,
        first: buttons - chips,
    }
}

/// Что под точкой экрана настроек `at` во вкладке: поле поиска, верх и строки списка.
pub(super) fn under(
    painter: &Painter,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    (width, height): (f32, usize),
    at: (f64, f64),
) -> Option<SettingsSpot> {
    let body = frame.body as usize;
    if top(painter, frame, view, body).field.rect.contains(at) {
        return Some(SettingsSpot::Field(0));
    }
    let _ = width;
    key_spot_at(painter, frame, (view, scroll), height, at)
        .map(|spot| SettingsSpot::Spot(SettingsPart::Keys(spot)))
}

/// Поле поиска вкладки в точках экрана настроек.
pub(super) fn search_field(
    painter: &Painter,
    frame: SettingsColumns,
    view: &KeysView,
) -> FieldLayout {
    top(painter, frame, view, frame.body as usize).field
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
    let head = top(painter, frame, view, body);
    if head.toggle.contains(at) {
        return Some(KeySpot::ByPress);
    }
    if head.reset.contains(at) && view.changed {
        return Some(KeySpot::ResetAll);
    }
    let high = painter.style.scale.size(CONTROL);
    for (index, (left, right)) in head.segments.iter().enumerate() {
        let place = Rect {
            left: *left,
            top: head.row,
            width: right - left,
            height: high,
        };
        if place.contains(at) {
            return Some(KeySpot::Segment(index));
        }
    }
    let list = body + pinned(ui) as usize;
    if at.1 < list as f64 || at.1 >= height as f64 {
        return None;
    }
    let at = (at.0, at.1 - list as f64);
    let (left, wide) = column(frame, ui);
    let (places, _) = plan(view, ui);
    for (index, (line, &(top, _))) in view.lines.iter().zip(&places).enumerate() {
        let KeyLineView::Act(row) = line else {
            continue;
        };
        let y = top - scroll;
        let place = key_row_layout(painter, row, (left, wide), y);
        if !place.rect.contains(at) {
            continue;
        }
        let gap = CHIP_GAP * ui;
        let tall = painter.style.scale.size(SETTING_ROW_HEIGHT);
        let button = |left: f32| Rect {
            left,
            top: place.chip_top,
            width: BUTTON * ui,
            height: painter.style.scale.size(BUTTON),
        };
        // Кнопки строки видны у выбранной и наведённой: под указателем она наведена.
        if button(place.buttons).contains(at) {
            return Some(KeySpot::Add(index));
        }
        if row.changed && button(place.buttons + (BUTTON + 4.0) * ui).contains(at) {
            return Some(KeySpot::Reset(index));
        }
        let mut x = place.first;
        for (chip, (view, width)) in row.chips.iter().zip(&place.widths).enumerate() {
            let shown = KeyChip {
                label: &view.label,
                state: view.state,
                at: (x, place.chip_top),
                surface: 0,
                hovered: false,
                remove_hovered: false,
                removable: true,
            };
            if shown
                .remove_button(painter)
                .is_some_and(|it| it.contains(at))
            {
                return Some(KeySpot::Remove(index, chip));
            }
            let whole = Rect {
                left: x,
                top: place.chip_top,
                width: *width,
                height: painter.style.scale.size(KEY_CHIP_HEIGHT),
            };
            if whole.contains(at) {
                return Some(KeySpot::Chip(index, chip));
            }
            x += width + gap;
        }

        if row.problem.is_some() {
            let name_left = left + ROW_PAD * ui;
            let room = (place.first - name_left - 8.0 * ui).max(0.0);
            let used = painter
                .fonts
                .fit(Face::Body, &row.name, room, painter.style.scale)
                .width();
            let icon = Rect {
                left: name_left + used + 6.0 * ui,
                top: painter.style.scale.icon_top(Size::S16, y as i32, tall),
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

/// Рисует вкладку на экране настроек `(width, height)`; `hover` - что под указателем.
pub(super) fn paint(
    painter: &mut Painter,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    (width, height): (usize, usize),
    hover: Option<SettingsSpot>,
) {
    let ui = painter.style.scale.ui;
    let body = frame.body as usize;
    let top_height = pinned(ui) as usize;
    let hovered = match hover {
        Some(SettingsSpot::Spot(SettingsPart::Keys(spot))) => Some(spot),
        _ => None,
    };
    let field = hover == Some(SettingsSpot::Field(0));
    let list = PixelRect {
        left: 0,
        top: body + top_height,
        width,
        height: height.saturating_sub(body + top_height),
    };
    painter.part(list, |painter| {
        paint_list(painter, frame, (view, scroll), list.height, hovered)
    });
    let head = PixelRect {
        left: 0,
        top: body,
        width,
        height: top_height,
    };
    painter.part(head, |painter| {
        paint_top(painter, frame, view, (hovered, field))
    });
    let line = (body + top_height) as i32 - painter.style.scale.size(1.0) as i32;
    let hair = painter.style.theme.hair;
    painter.out.fill(
        (frame.nav, width as f32),
        line,
        painter.style.scale.size(1.0),
        hair,
    );
    if let (Some(popup), Some(at)) = (&view.popup, anchor(painter, frame, (view, scroll), body)) {
        paint_popup(painter, popup, at, (width as f32, height), hovered);
    }
}

fn paint_top(
    painter: &mut Painter,
    frame: SettingsColumns,
    view: &KeysView,
    (hovered_spot, field_lit): (Option<KeySpot>, bool),
) {
    let theme = painter.style.theme;
    let (ui, sc) = (painter.style.scale.ui, painter.style.scale);
    let place = top(painter, frame, view, 0);
    let (input, focus) = match &view.search {
        KeySearch::Text {
            text,
            caret,
            selection,
        } => (
            InputView {
                text,
                caret: *caret,
                selection: *selection,
            },
            caret.is_some(),
        ),
        KeySearch::Press(_) => (
            InputView {
                text: "",
                caret: None,
                selection: None,
            },
            true,
        ),
    };
    let field = place.field;
    let style = FieldState {
        focus,
        hovered: field_lit,
        is_error: false,
    };
    painter.field(field, input, style);
    let (top, tall) = (field.rect.top, field.rect.height);
    let pad = SEARCH_PAD * ui;
    painter.icon(
        Icon::Search,
        Size::S16,
        (field.rect.left + pad, top, tall),
        theme.dim,
    );
    let text_left = field.text.0;
    let empty = match &view.search {
        KeySearch::Text { text, .. } if text.is_empty() => Some(t(UiText::FindAct)),
        KeySearch::Press(None) => Some(t(UiText::PressShortcut)),
        _ => None,
    };
    if let Some(empty) = empty {
        let at = (text_left, sc.centered(Face::Body, top, tall));
        painter.write(Face::Body, empty, at, theme.dim);
    }
    if let KeySearch::Press(Some(label)) = &view.search {
        let chip_top = top + (tall as i32 - sc.size(KEY_CHIP_HEIGHT) as i32) / 2;
        let chip = KeyChip {
            label,
            state: ChipState::Normal,
            at: (text_left - 4.0 * ui, chip_top),
            surface: theme.background,
            hovered: false,
            remove_hovered: false,
            removable: false,
        };
        chip.paint(painter);
    }
    let toggle = GhostButton {
        rect: place.toggle,
        radius: 6.0,
        surface: theme.background,
        hovered: hovered_spot == Some(KeySpot::ByPress),
        is_on: view.searches_by_key_press,
        disabled: false,
    };
    painter.icon_button((Icon::Keyboard, theme.dim), toggle);
    let segments = Control::Segments(view.segments.clone(), view.segment);
    let hovered =
        (0..view.segments.len()).find(|&index| hovered_spot == Some(KeySpot::Segment(index)));
    let state = (false, hovered.is_some(), hovered.map(RowPart::Pick));
    paint_control(painter, &segments, (place.from, place.to, place.row), state);
    let reset = GhostButton {
        rect: place.reset,
        radius: 4.0,
        surface: theme.background,
        hovered: hovered_spot == Some(KeySpot::ResetAll) && view.changed,
        is_on: false,
        disabled: !view.changed,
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
    let (ui, sc) = (painter.style.scale.ui, painter.style.scale);
    let (left, wide) = column(frame, ui);
    let (places, _) = plan(view, ui);
    if places.is_empty() {
        let top = ((EMPTY_TOP * ui) - scroll) as i32;
        painter.list_empty(
            ((left, left + wide), top, sc.size(SETTING_ROW_HEIGHT)),
            &view.empty,
        );
    }
    let hovered = hovered_spot.and_then(line_of);
    for (index, (line, &(top, tall))) in view.lines.iter().zip(&places).enumerate() {
        let y = top - scroll;
        let shown = y + tall >= 0.0 && y <= height as f32;
        match line {
            KeyLineView::Group { name, context } if shown => {
                let y = y as i32;
                let used = painter.write(Face::Strong, name, (left, y), theme.text);
                let at = (left + used + 8.0 * ui, y + ui as i32);
                painter.write(Face::Caption, context, at, theme.dim);
            }
            KeyLineView::Group { .. } => {}
            KeyLineView::Act(row) if shown => {
                let state = (view.selected == Some(index), hovered == Some(index));
                paint_row(
                    painter,
                    (index, (left, wide), y),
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
    (index, (left, wide), y): (usize, (f32, f32), f32),
    (row, (selected, lit_row)): (&KeyRow, (bool, bool)),
    hovered: Option<KeySpot>,
) {
    let theme = painter.style.theme;
    let (ui, sc) = (painter.style.scale.ui, painter.style.scale);
    let place = key_row_layout(painter, row, (left, wide), y);
    let (top, tall) = (place.rect.top, place.rect.height);
    let fill = match (selected, lit_row) {
        (true, _) => Some(blend(theme.background, theme.text, FILL_SELECTED)),
        (false, true) => Some(blend(theme.background, theme.text, FILL_HOVER)),
        _ => None,
    };
    if let Some(fill) = fill {
        painter
            .out
            .round((left, left + wide), (top, tall), 4.0 * ui, fill);
    }
    let surface = fill.unwrap_or(theme.background);
    let name_left = left + ROW_PAD * ui;
    let mut x = place.first;
    let room = (x - name_left - 8.0 * ui).max(0.0);
    let name = painter.fonts.fit(Face::Body, &row.name, room, sc);
    let color = if row.changed {
        theme.accent
    } else {
        theme.text
    };
    let text_top = sc.centered(Face::Body, top, tall);
    painter.out.text(&name, (name_left, text_top), color);
    let used = name.width();
    let shown = name.text().to_owned();
    painter.underline(Face::Body, (&shown, &row.letters), (name_left, text_top));
    if row.problem.is_some() {
        let at = (
            name_left + used + 6.0 * ui,
            sc.icon_top(Size::S16, top, tall),
        );
        painter
            .out
            .icon(Icon::Warning, Size::S16, at, theme.warning);
    }
    let gap = CHIP_GAP * ui;
    for (at, (chip, width)) in row.chips.iter().zip(&place.widths).enumerate() {
        let shown = KeyChip {
            label: &chip.label,
            state: chip.state,
            at: (x, place.chip_top),
            surface,
            hovered: matches!(hovered, Some(KeySpot::Chip(line, it) | KeySpot::Remove(line, it)) if (line, it) == (index, at)),
            remove_hovered: hovered == Some(KeySpot::Remove(index, at)),
            removable: true,
        };
        shown.paint(painter);
        x += width + gap;
    }
    if selected || lit_row {
        let button = |painter: &mut Painter, at: f32, (icon, spot): (Icon, KeySpot)| {
            let ghost = GhostButton {
                rect: Rect {
                    left: at,
                    top: place.chip_top,
                    width: BUTTON * ui,
                    height: sc.size(BUTTON),
                },
                radius: 4.0,
                surface,
                hovered: hovered == Some(spot),
                is_on: false,
                disabled: false,
            };
            painter.icon_button((icon, theme.dim), ghost);
        };
        button(painter, place.buttons, (Icon::Plus, KeySpot::Add(index)));
        if row.changed {
            let reset = (Icon::RotateCcw, KeySpot::Reset(index));
            button(painter, place.buttons + (BUTTON + 4.0) * ui, reset);
        }
    }
}
