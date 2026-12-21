//! Вкладка "Клавиши": закреплённый верх (поле поиска, поиск по нажатию, сегменты, "Сбросить
//! все"), действия группами с плашками и кнопками строки, всплывающая поверхность записи.

pub(crate) mod view;

use super::{
    SettingsSpot,
    row::{control_edges, paint_control, segment_edges},
};
use crate::{
    draw::{
        Area, ChipState, FILL_HOVER, FILL_SELECTED, Face, FieldLayout, Icon, InputView, Rect, Size,
        canvas::blend,
        pen::{
            FieldState, GhostButton, KEY_CHIP, KeyChip, Pen,
            field::FieldBorder as FieldFrame,
            settings::{
                keys::view::{
                    BUTTON, BUTTONS, CHIP_GAP, EMPTY_TOP, KeyLine, KeyRow, KeySearch, KeySpot,
                    KeysView, SEARCH, SEARCH_GAP, SEARCH_PAD, SEGMENTS_GAP, column, pinned, plan,
                },
                layout::SettingsColumns,
                view::{BODY_TOP, CONTROL, Control, ROW, ROW_PAD, RowPart, SettingsPart},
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

fn top(pen: &Pen, frame: SettingsColumns, view: &KeysView, body: usize) -> KeysHeader {
    let theme = &pen.look.theme;
    let (ui, sc) = (pen.look.scale.ui, pen.look.scale);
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
    let sign = sc.icon(Size::S16);
    let text_left = left + pad + sign + 8.0 * ui;
    let field = FieldLayout {
        rect,
        text: (text_left, (rect.right() - pad - text_left).max(0.0)),
        face: Face::Body,
        frame: Some(FieldFrame {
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
    let (from, to) = control_edges(pen, &segments, left);
    let (from, to) = (left, left + (to - from));
    let high = sc.size(CONTROL);
    let label = t(UiText::ResetAll);
    let wide_reset = pen.labeled_width(Face::Body, label);
    let reset = Rect {
        left: left + wide - wide_reset,
        top: row,
        width: wide_reset,
        height: high,
    };

    KeysHeader {
        field,
        toggle,
        segments: segment_edges(pen, &view.segments, from),
        row,
        from,
        to,
        reset,
    }
}

/// Места строки действия с верхом `y`: ширины плашек, кнопки строки.
struct RowPlace {
    rect: Rect,
    widths: Vec<f32>,
    chip_top: i32,
    buttons: f32,
    /// Левый край первой плашки.
    first: f32,
}

fn row_place(pen: &Pen, row: &KeyRow, (left, wide): (f32, f32), y: f32) -> RowPlace {
    let (ui, sc) = (pen.look.scale.ui, pen.look.scale);
    let top = y as i32;
    let tall = sc.size(ROW);
    let right = left + wide - ROW_PAD * ui;
    let buttons = right - BUTTONS * ui;
    let widths: Vec<f32> = (row.chips.iter())
        .map(|chip| {
            let shown = KeyChip {
                label: &chip.label,
                look: chip.look,
                at: (0.0, 0),
                under: 0,
                lit: false,
                remove_hovered: false,
                removable: true,
            };
            shown.width(pen)
        })
        .collect();
    let gap = CHIP_GAP * ui;
    let chips: f32 = widths.iter().map(|width| width + gap).sum();
    let chip_top = top + (tall as i32 - sc.size(KEY_CHIP) as i32) / 2;

    RowPlace {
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

/// Что под точкой модалки `at` во вкладке: поле поиска, верх и строки списка.
pub(super) fn under(
    pen: &Pen,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    (width, height): (f32, usize),
    at: (f64, f64),
) -> Option<SettingsSpot> {
    let body = frame.body as usize;
    if top(pen, frame, view, body).field.rect.contains(at) {
        return Some(SettingsSpot::Field(0));
    }
    let _ = width;
    spot_under(pen, frame, (view, scroll), height, at)
        .map(|spot| SettingsSpot::Spot(SettingsPart::Keys(spot)))
}

/// Поле поиска вкладки в точках модалки.
pub(super) fn search_field(pen: &Pen, frame: SettingsColumns, view: &KeysView) -> FieldLayout {
    top(pen, frame, view, frame.body as usize).field
}

fn spot_under(
    pen: &Pen,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    height: usize,
    at: (f64, f64),
) -> Option<KeySpot> {
    let ui = pen.look.scale.ui;
    let body = frame.body as usize;
    let head = top(pen, frame, view, body);
    if head.toggle.contains(at) {
        return Some(KeySpot::ByPress);
    }
    if head.reset.contains(at) && view.changed {
        return Some(KeySpot::ResetAll);
    }
    let high = pen.look.scale.size(CONTROL);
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
        let KeyLine::Act(row) = line else {
            continue;
        };
        let y = top - scroll;
        let place = row_place(pen, row, (left, wide), y);
        if !place.rect.contains(at) {
            continue;
        }
        let gap = CHIP_GAP * ui;
        let tall = pen.look.scale.size(ROW);
        let button = |left: f32| Rect {
            left,
            top: place.chip_top,
            width: BUTTON * ui,
            height: pen.look.scale.size(BUTTON),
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
                look: view.look,
                at: (x, place.chip_top),
                under: 0,
                lit: false,
                remove_hovered: false,
                removable: true,
            };
            if shown.remove_button(pen).is_some_and(|it| it.contains(at)) {
                return Some(KeySpot::Remove(index, chip));
            }
            let whole = Rect {
                left: x,
                top: place.chip_top,
                width: *width,
                height: pen.look.scale.size(KEY_CHIP),
            };
            if whole.contains(at) {
                return Some(KeySpot::Chip(index, chip));
            }
            x += width + gap;
        }

        if row.problem.is_some() {
            let name_left = left + ROW_PAD * ui;
            let room = (place.first - name_left - 8.0 * ui).max(0.0);
            let used = pen
                .fonts
                .fit(Face::Body, &row.name, room, pen.look.scale)
                .width();
            let sign = Rect {
                left: name_left + used + 6.0 * ui,
                top: pen.look.scale.icon_top(Size::S16, y as i32, tall),
                width: pen.look.scale.icon(Size::S16),
                height: pen.look.scale.size(16.0),
            };
            if sign.contains(at) {
                return Some(KeySpot::Problem(index));
            }
        }
        return Some(KeySpot::Row(index));
    }

    None
}

/// Рисует вкладку в модалке `(width, height)`; `hover` - что под указателем.
pub(super) fn paint(
    pen: &mut Pen,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    (width, height): (usize, usize),
    hover: Option<SettingsSpot>,
) {
    let ui = pen.look.scale.ui;
    let body = frame.body as usize;
    let top_height = pinned(ui) as usize;
    let lit = match hover {
        Some(SettingsSpot::Spot(SettingsPart::Keys(spot))) => Some(spot),
        _ => None,
    };
    let field = hover == Some(SettingsSpot::Field(0));
    let list = Area {
        left: 0,
        top: body + top_height,
        width,
        height: height.saturating_sub(body + top_height),
    };
    pen.part(list, |pen| {
        paint_list(pen, frame, (view, scroll), list.height, lit)
    });
    let head = Area {
        left: 0,
        top: body,
        width,
        height: top_height,
    };
    pen.part(head, |pen| paint_top(pen, frame, view, (lit, field)));
    let line = (body + top_height) as i32 - pen.look.scale.size(1.0) as i32;
    let hair = pen.look.theme.hair;
    pen.out.fill(
        (frame.nav, width as f32),
        line,
        pen.look.scale.size(1.0),
        hair,
    );
    if let (Some(popup), Some(at)) = (&view.popup, anchor(pen, frame, (view, scroll), body)) {
        paint_popup(pen, popup, at, (width as f32, height), lit);
    }
}

fn paint_top(
    pen: &mut Pen,
    frame: SettingsColumns,
    view: &KeysView,
    (lit, field_lit): (Option<KeySpot>, bool),
) {
    let theme = pen.look.theme;
    let (ui, sc) = (pen.look.scale.ui, pen.look.scale);
    let place = top(pen, frame, view, 0);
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
    let look = FieldState {
        focus,
        lit: field_lit,
        error: false,
    };
    pen.field(field, input, look);
    let (top, tall) = (field.rect.top, field.rect.height);
    let pad = SEARCH_PAD * ui;
    pen.icon(
        Icon::Search,
        Size::S16,
        (field.rect.left + pad, top, tall),
        theme.dim,
    );
    let text_left = field.text.0;
    let empty = match &view.search {
        KeySearch::Text { text, .. } if text.is_empty() => Some(t(UiText::FindAct)),
        KeySearch::Press(None) => Some(t(UiText::PressStroke)),
        _ => None,
    };
    if let Some(empty) = empty {
        let at = (text_left, sc.centered(Face::Body, top, tall));
        pen.write(Face::Body, empty, at, theme.dim);
    }
    if let KeySearch::Press(Some(label)) = &view.search {
        let chip_top = top + (tall as i32 - sc.size(KEY_CHIP) as i32) / 2;
        let chip = KeyChip {
            label,
            look: ChipState::Normal,
            at: (text_left - 4.0 * ui, chip_top),
            under: theme.background,
            lit: false,
            remove_hovered: false,
            removable: false,
        };
        chip.paint(pen);
    }
    let toggle = GhostButton {
        rect: place.toggle,
        radius: 6.0,
        surface: theme.background,
        hovered: lit == Some(KeySpot::ByPress),
        is_on: view.searches_by_key_press,
        disabled: false,
    };
    pen.icon_button((Icon::Keyboard, theme.dim), toggle);
    let segments = Control::Segments(view.segments.clone(), view.segment);
    let hovered = (0..view.segments.len()).find(|&index| lit == Some(KeySpot::Segment(index)));
    let state = (false, hovered.is_some(), hovered.map(RowPart::Pick));
    paint_control(pen, &segments, (place.from, place.to, place.row), state);
    let reset = GhostButton {
        rect: place.reset,
        radius: 4.0,
        surface: theme.background,
        hovered: lit == Some(KeySpot::ResetAll) && view.changed,
        is_on: false,
        disabled: !view.changed,
    };
    let sign = (Icon::RotateCcw, t(UiText::ResetAll), Face::Body);
    pen.labeled_button(sign, reset, theme.muted);
}

fn paint_list(
    pen: &mut Pen,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    height: usize,
    lit: Option<KeySpot>,
) {
    let theme = pen.look.theme;
    let (ui, sc) = (pen.look.scale.ui, pen.look.scale);
    let (left, wide) = column(frame, ui);
    let (places, _) = plan(view, ui);
    if places.is_empty() {
        let top = ((EMPTY_TOP * ui) - scroll) as i32;
        pen.list_empty(((left, left + wide), top, sc.size(ROW)), &view.empty);
    }
    let hovered = lit.and_then(line_of);
    for (index, (line, &(top, tall))) in view.lines.iter().zip(&places).enumerate() {
        let y = top - scroll;
        let shown = y + tall >= 0.0 && y <= height as f32;
        match line {
            KeyLine::Group { name, context } if shown => {
                let y = y as i32;
                let used = pen.write(Face::Strong, name, (left, y), theme.text);
                let at = (left + used + 8.0 * ui, y + ui as i32);
                pen.write(Face::Caption, context, at, theme.dim);
            }
            KeyLine::Group { .. } => {}
            KeyLine::Act(row) if shown => {
                let state = (view.picked == Some(index), hovered == Some(index));
                paint_row(pen, (index, (left, wide), y), (row, state), lit);
            }
            KeyLine::Act(_) => {}
        }
    }
}

fn paint_row(
    pen: &mut Pen,
    (index, (left, wide), y): (usize, (f32, f32), f32),
    (row, (picked, lit_row)): (&KeyRow, (bool, bool)),
    lit: Option<KeySpot>,
) {
    let theme = pen.look.theme;
    let (ui, sc) = (pen.look.scale.ui, pen.look.scale);
    let place = row_place(pen, row, (left, wide), y);
    let (top, tall) = (place.rect.top, place.rect.height);
    let fill = match (picked, lit_row) {
        (true, _) => Some(blend(theme.background, theme.text, FILL_SELECTED)),
        (false, true) => Some(blend(theme.background, theme.text, FILL_HOVER)),
        _ => None,
    };
    if let Some(fill) = fill {
        pen.out
            .round((left, left + wide), (top, tall), 4.0 * ui, fill);
    }
    let under = fill.unwrap_or(theme.background);
    let name_left = left + ROW_PAD * ui;
    let mut x = place.first;
    let room = (x - name_left - 8.0 * ui).max(0.0);
    let name = pen.fonts.fit(Face::Body, &row.name, room, sc);
    let color = if row.changed {
        theme.accent
    } else {
        theme.text
    };
    let text_top = sc.centered(Face::Body, top, tall);
    pen.out.text(&name, (name_left, text_top), color);
    let used = name.width();
    let shown = name.text().to_owned();
    pen.underline(Face::Body, (&shown, &row.letters), (name_left, text_top));
    if row.problem.is_some() {
        let at = (
            name_left + used + 6.0 * ui,
            sc.icon_top(Size::S16, top, tall),
        );
        pen.out.icon(Icon::Warning, Size::S16, at, theme.warning);
    }
    let gap = CHIP_GAP * ui;
    for (at, (chip, width)) in row.chips.iter().zip(&place.widths).enumerate() {
        let shown = KeyChip {
            label: &chip.label,
            look: chip.look,
            at: (x, place.chip_top),
            under,
            lit: matches!(lit, Some(KeySpot::Chip(line, it) | KeySpot::Remove(line, it)) if (line, it) == (index, at)),
            remove_hovered: lit == Some(KeySpot::Remove(index, at)),
            removable: true,
        };
        shown.paint(pen);
        x += width + gap;
    }
    if picked || lit_row {
        let button = |pen: &mut Pen, at: f32, (sign, spot): (Icon, KeySpot)| {
            let ghost = GhostButton {
                rect: Rect {
                    left: at,
                    top: place.chip_top,
                    width: BUTTON * ui,
                    height: sc.size(BUTTON),
                },
                radius: 4.0,
                surface: under,
                hovered: lit == Some(spot),
                is_on: false,
                disabled: false,
            };
            pen.icon_button((sign, theme.dim), ghost);
        };
        button(pen, place.buttons, (Icon::Plus, KeySpot::Add(index)));
        if row.changed {
            let reset = (Icon::RotateCcw, KeySpot::Reset(index));
            button(pen, place.buttons + (BUTTON + 4.0) * ui, reset);
        }
    }
}
