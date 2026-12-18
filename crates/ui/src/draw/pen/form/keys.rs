//! Вкладка "Клавиши": закреплённый верх (поле поиска, поиск по нажатию, сегменты, "Сбросить
//! все"), действия группами с плашками и кнопками строки, всплывающая поверхность записи.

use super::{
    FormSpot,
    row::{control_edges, paint_control, segment_edges},
};
use crate::{
    draw::{
        Area, Elevation, Face, FieldSpot, Icon, Size,
        pen::{FieldLook, Fill, Ghost, KEY_CHIP, KeyChip, Pen, Solid, anchor_by},
    },
    keys::Act,
    paint::{
        FILL_HOVER, FILL_SELECTED, KeyLine, KeyPopup, KeyRow, KeySearch, KeySpot, KeysView, Part,
        Rect, Spot, VerdictTone, blend,
        chrome::form::{
            BODY_TOP, CONTROL, Control, ROW, ROW_PAD,
            keys::{
                BUTTON, BUTTONS, CHIP_GAP, EMPTY_TOP, SEARCH, SEARCH_GAP, SEARCH_PAD, SEGMENTS_GAP,
                column, pinned, plan,
            },
            keys_popup::{
                ADD, BUTTON as POPUP_BUTTON, BUTTONS_GAP, CHIP_GAP as POPUP_CHIP_GAP, CHIPS, NAME,
                NOTE, PAD, SIGN_GAP, VERDICT, VERDICT_GAP, WIDTH,
            },
            layout::Frame,
        },
        kit::{ChipLook, Frame as FieldFrame, Input},
        line_height,
    },
    text::{Text, t},
};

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
struct Top {
    field: FieldSpot,
    toggle: Rect,
    segments: Vec<(f32, f32)>,
    row: i32,
    from: f32,
    to: f32,
    reset: Rect,
}

fn top(pen: &Pen, frame: Frame, view: &KeysView, body: usize) -> Top {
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
    let field = FieldSpot {
        rect,
        text: (text_left, (rect.right() - pad - text_left).max(0.0)),
        face: Face::Body,
        frame: Some(FieldFrame {
            radius: 6.0,
            under: theme.background,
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
    let label = t(Text::ResetAll);
    let wide_reset = pen.labeled_width(Face::Body, label);
    let reset = Rect {
        left: left + wide - wide_reset,
        top: row,
        width: wide_reset,
        height: high,
    };

    Top {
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
                cross: false,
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

/// Точка окна модалки, у которой встаёт поверхность записи; `None` - её строки нет.
fn anchor(
    pen: &Pen,
    frame: Frame,
    (view, scroll): (&KeysView, f32),
    body: usize,
) -> Option<(f64, f64)> {
    let popup = view.popup.as_ref()?;
    let ui = pen.look.scale.ui;
    let (places, _) = plan(view, ui);
    let KeyLine::Act(row) = view.lines.get(popup.line)? else {
        return None;
    };
    let (top, _) = *places.get(popup.line)?;
    let place = row_place(pen, row, column(frame, ui), top - scroll);
    let gap = CHIP_GAP * ui;
    let below = |x: f32| {
        (
            f64::from(x),
            f64::from(place.chip_top) + f64::from(KEY_CHIP * ui),
        )
    };
    let at = match popup.chip {
        Some(chip) => {
            let before: f32 = place
                .widths
                .iter()
                .take(chip)
                .map(|width| width + gap)
                .sum();
            below(place.first + before)
        }
        None => below(place.buttons),
    };
    let list = body + pinned(ui) as usize;

    Some((at.0, at.1 + list as f64))
}

/// Строки итога по ширине поверхности.
fn verdict_lines(pen: &Pen, text: &str, tone: VerdictTone) -> Vec<String> {
    let ui = pen.look.scale.ui;
    let sign = match tone {
        VerdictTone::Hint => 0.0,
        _ => pen.look.scale.icon(Size::S16) + SIGN_GAP * ui,
    };
    let room = (WIDTH - 2.0 * PAD) * ui - sign;
    let mut lines = vec![String::new()];
    let mut used = 0.0;
    for word in text.split_inclusive(' ') {
        let wide = pen.width(Face::Body, word);
        if used + wide > room && !lines.last().is_some_and(String::is_empty) {
            lines.push(String::new());
            used = 0.0;
        }
        lines.last_mut().expect("строк хотя бы одна").push_str(word);
        used += wide;
    }

    lines
}

/// Место поверхности записи в модалке `(width, height)` и строки итога.
fn popup_rect(
    pen: &Pen,
    popup: &KeyPopup,
    at: (f64, f64),
    (width, height): (f32, usize),
) -> (Rect, Vec<String>) {
    let ui = pen.look.scale.ui;
    let lines = (popup.verdict.as_ref()).map_or_else(Vec::new, |verdict| {
        verdict_lines(pen, &verdict.text, verdict.tone)
    });
    let verdict = popup.verdict.as_ref().map_or(0.0, |verdict| {
        let note = if verdict.note.is_empty() { 0.0 } else { NOTE };
        VERDICT_GAP + VERDICT * lines.len() as f32 + note
    });
    let buttons = if popup.buttons {
        BUTTONS_GAP + POPUP_BUTTON
    } else {
        0.0
    };
    let tall = pen
        .look
        .scale
        .size(2.0 * PAD + NAME + CHIPS + verdict + buttons);
    let away = (4.0 * ui) as i32;
    let whole = Area {
        left: 0,
        top: 0,
        width: width as usize,
        height,
    };
    let rect = anchor_by(
        line_height(ui),
        at,
        (WIDTH * ui, tall),
        whole,
        (away, 8.0 * ui),
    );

    (rect, lines)
}

/// Места частей поверхности записи: плашки, "+", кнопки.
struct PopupPlace {
    /// Плашка, её крестик и нажимается ли она.
    chips: Vec<(Rect, Option<Rect>, bool)>,
    add: Rect,
    confirm: Option<Rect>,
    cancel: Option<Rect>,
}

fn popup_place(pen: &Pen, popup: &KeyPopup, rect: Rect, lines: usize) -> PopupPlace {
    let (ui, sc) = (pen.look.scale.ui, pen.look.scale);
    let pad = PAD * ui;
    let left = rect.left + pad;
    let mut y = rect.top + pad as i32;
    y += sc.size(NAME) as i32;
    let chip_top = y + (sc.size(CHIPS) as i32 - sc.size(KEY_CHIP) as i32) / 2;
    let mut x = left;
    let mut chips = Vec::new();
    for (at, chip) in popup.chips.iter().enumerate() {
        let look = popup_look(popup, at, chip.look);
        let removable = !matches!(look, ChipLook::Record | ChipLook::Fixed);
        let shown = KeyChip {
            label: &chip.label,
            look,
            at: (x, chip_top),
            under: 0,
            lit: false,
            cross: false,
            removable,
        };
        let width = shown.width(pen);
        let whole = Rect {
            left: x,
            top: chip_top,
            width,
            height: sc.size(KEY_CHIP),
        };
        let pressed = !matches!(look, ChipLook::Record | ChipLook::Fixed);
        chips.push((whole, shown.cross(pen), pressed));
        x += width + POPUP_CHIP_GAP * ui;
    }
    let add = Rect {
        left: x,
        top: chip_top,
        width: ADD * ui,
        height: sc.size(ADD),
    };
    y += sc.size(CHIPS) as i32;
    if let Some(verdict) = &popup.verdict {
        y += (VERDICT_GAP * ui) as i32;
        y += (lines * sc.size(VERDICT)) as i32;
        if !verdict.note.is_empty() {
            y += sc.size(NOTE) as i32;
        }
    }
    let (mut confirm, mut cancel) = (None, None);
    if popup.buttons {
        y += (BUTTONS_GAP * ui) as i32;
        let mut right = rect.right() - pad;
        let height = sc.size(POPUP_BUTTON);
        if let Some((label, _)) = &popup.main {
            let width = pen.solid_width(POPUP_BUTTON, (None, label, Some(Act::ListAccept)));
            right -= width;
            confirm = Some(Rect {
                left: right,
                top: y,
                width,
                height,
            });
            right -= 8.0 * ui;
        }
        let label = t(Text::Cancel);
        let width = pen.solid_width(POPUP_BUTTON, (None, label, Some(Act::CommonCancel)));
        cancel = Some(Rect {
            left: right - width,
            top: y,
            width,
            height,
        });
    }

    PopupPlace {
        chips,
        add,
        confirm,
        cancel,
    }
}

fn popup_look(popup: &KeyPopup, at: usize, look: ChipLook) -> ChipLook {
    match popup.focus == Some(at) {
        true => ChipLook::Focus,
        false => look,
    }
}

/// Что под точкой модалки `at` во всплывающей поверхности записи; `Some(None)` - пустое место
/// поверхности, нажатия она не пропускает.
pub(super) fn popup_under(
    pen: &Pen,
    (frame, width, height): (Frame, f32, usize),
    view: &KeysView,
    scroll: f32,
    at: (f64, f64),
) -> Option<Option<KeySpot>> {
    let popup = view.popup.as_ref()?;
    let body = frame.body as usize;
    let anchor = anchor(pen, frame, (view, scroll), body)?;
    let (rect, lines) = popup_rect(pen, popup, anchor, (width, height));
    if !rect.contains(at) {
        return None;
    }
    let place = popup_place(pen, popup, rect, lines.len());
    if place.confirm.is_some_and(|it| it.contains(at)) {
        return Some(Some(KeySpot::Confirm));
    }
    if place.cancel.is_some_and(|it| it.contains(at)) {
        return Some(Some(KeySpot::Cancel));
    }
    if place.add.contains(at) {
        return Some(Some(KeySpot::PopupAdd));
    }
    for (chip, (whole, cross, pressed)) in place.chips.iter().enumerate().rev() {
        if cross.is_some_and(|it| it.contains(at)) {
            return Some(Some(KeySpot::PopupRemove(chip)));
        }
        if *pressed && whole.contains(at) {
            return Some(Some(KeySpot::PopupChip(chip)));
        }
    }

    Some(None)
}

/// Что под точкой модалки `at` во вкладке: поле поиска, верх и строки списка.
pub(super) fn under(
    pen: &Pen,
    frame: Frame,
    (view, scroll): (&KeysView, f32),
    (width, height): (f32, usize),
    at: (f64, f64),
) -> Option<FormSpot> {
    let body = frame.body as usize;
    if top(pen, frame, view, body).field.rect.contains(at) {
        return Some(FormSpot::Field(0));
    }
    let _ = width;
    spot_under(pen, frame, (view, scroll), height, at).map(|spot| FormSpot::Spot(Spot::Keys(spot)))
}

/// Поле поиска вкладки в точках модалки.
pub(super) fn search_field(pen: &Pen, frame: Frame, view: &KeysView) -> FieldSpot {
    top(pen, frame, view, frame.body as usize).field
}

fn spot_under(
    pen: &Pen,
    frame: Frame,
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
                cross: false,
                removable: true,
            };
            if shown.cross(pen).is_some_and(|it| it.contains(at)) {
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
    frame: Frame,
    (view, scroll): (&KeysView, f32),
    (width, height): (usize, usize),
    hover: Option<FormSpot>,
) {
    let ui = pen.look.scale.ui;
    let body = frame.body as usize;
    let top_height = pinned(ui) as usize;
    let lit = match hover {
        Some(FormSpot::Spot(Spot::Keys(spot))) => Some(spot),
        _ => None,
    };
    let field = hover == Some(FormSpot::Field(0));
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
    frame: Frame,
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
            Input {
                text,
                caret: *caret,
                selection: *selection,
            },
            caret.is_some(),
        ),
        KeySearch::Press(_) => (
            Input {
                text: "",
                caret: None,
                selection: None,
            },
            true,
        ),
    };
    let field = place.field;
    let look = FieldLook {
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
        KeySearch::Text { text, .. } if text.is_empty() => Some(t(Text::FindAct)),
        KeySearch::Press(None) => Some(t(Text::PressStroke)),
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
            look: ChipLook::Rest,
            at: (text_left - 4.0 * ui, chip_top),
            under: theme.background,
            lit: false,
            cross: false,
            removable: false,
        };
        chip.paint(pen);
    }
    let toggle = Ghost {
        rect: place.toggle,
        radius: 6.0,
        surface: theme.background,
        lit: lit == Some(KeySpot::ByPress),
        on: view.by_press,
        disabled: false,
    };
    pen.icon_button((Icon::Keyboard, theme.dim), toggle);
    let segments = Control::Segments(view.segments.clone(), view.segment);
    let hovered = (0..view.segments.len()).find(|&index| lit == Some(KeySpot::Segment(index)));
    let state = (false, hovered.is_some(), hovered.map(Part::Pick));
    paint_control(pen, &segments, (place.from, place.to, place.row), state);
    let reset = Ghost {
        rect: place.reset,
        radius: 4.0,
        surface: theme.background,
        lit: lit == Some(KeySpot::ResetAll) && view.changed,
        on: false,
        disabled: !view.changed,
    };
    let sign = (Icon::RotateCcw, t(Text::ResetAll), Face::Body);
    pen.labeled_button(sign, reset, theme.muted);
}

fn paint_list(
    pen: &mut Pen,
    frame: Frame,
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
            cross: lit == Some(KeySpot::Remove(index, at)),
            removable: true,
        };
        shown.paint(pen);
        x += width + gap;
    }
    if picked || lit_row {
        let button = |pen: &mut Pen, at: f32, (sign, spot): (Icon, KeySpot)| {
            let ghost = Ghost {
                rect: Rect {
                    left: at,
                    top: place.chip_top,
                    width: BUTTON * ui,
                    height: sc.size(BUTTON),
                },
                radius: 4.0,
                surface: under,
                lit: lit == Some(spot),
                on: false,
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

fn paint_popup(
    pen: &mut Pen,
    popup: &KeyPopup,
    at: (f64, f64),
    (width, height): (f32, usize),
    lit: Option<KeySpot>,
) {
    let theme = pen.look.theme;
    let (ui, sc) = (pen.look.scale.ui, pen.look.scale);
    let (rect, lines) = popup_rect(pen, popup, at, (width, height));
    let place = popup_place(pen, popup, rect, lines.len());
    pen.float(rect, Elevation::Low);
    let surface = theme.raised;
    let pad = PAD * ui;
    let left = rect.left + pad;
    let mut y = rect.top + pad as i32;
    let name_top = sc.centered(Face::Caption, y, sc.size(NAME));
    let room = rect.width - 2.0 * pad;
    let name = pen.fonts.fit(Face::Caption, &popup.name, room, sc);
    pen.out.text(&name, (left, name_top), theme.dim);
    y += sc.size(NAME) as i32;
    for (at, (chip, (whole, ..))) in popup.chips.iter().zip(&place.chips).enumerate() {
        let look = popup_look(popup, at, chip.look);
        let removable = !matches!(look, ChipLook::Record | ChipLook::Fixed);
        let shown = KeyChip {
            label: &chip.label,
            look,
            at: (whole.left, whole.top),
            under: surface,
            lit: matches!(lit, Some(KeySpot::PopupChip(it) | KeySpot::PopupRemove(it)) if it == at),
            cross: lit == Some(KeySpot::PopupRemove(at)),
            removable,
        };
        shown.paint(pen);
    }
    if popup.focus == Some(popup.chips.len()) {
        pen.focus_ring(place.add, 4.0 * ui, surface);
    }
    let ghost = Ghost {
        rect: place.add,
        radius: 4.0,
        surface,
        lit: lit == Some(KeySpot::PopupAdd),
        on: false,
        disabled: false,
    };
    pen.icon_button((Icon::Plus, theme.dim), ghost);
    y += sc.size(CHIPS) as i32;
    if let Some(verdict) = &popup.verdict {
        y += (VERDICT_GAP * ui) as i32;
        let line = sc.size(VERDICT);
        let sign = match verdict.tone {
            VerdictTone::Hint => None,
            VerdictTone::Free => Some((Icon::Check, theme.success)),
            VerdictTone::Warn => Some((Icon::Warning, theme.warning)),
            VerdictTone::Error => Some((Icon::Error, theme.error)),
        };
        let mut x = left;
        if let Some((sign, color)) = sign {
            pen.icon(sign, Size::S16, (x, y, line), color);
            x += sc.icon(Size::S16) + SIGN_GAP * ui;
        }
        let color = match verdict.tone {
            VerdictTone::Hint => theme.dim,
            VerdictTone::Error => theme.error,
            VerdictTone::Free | VerdictTone::Warn => theme.text,
        };
        let room = rect.right() - pad - x;
        for text in &lines {
            let at = (x, sc.centered(Face::Body, y, line));
            pen.write(Face::Body, text, at, color);
            y += line as i32;
        }
        if !verdict.note.is_empty() {
            let tall = sc.size(NOTE);
            let note = pen.fonts.fit(Face::Caption, &verdict.note, room, sc);
            let at = (x, sc.centered(Face::Caption, y, tall));
            pen.out.text(&note, at, theme.dim);
        }
    }
    if let (Some((label, disabled)), Some(rect)) = (&popup.main, place.confirm) {
        pen.solid(Solid {
            rect,
            kind: Fill::Primary,
            surface,
            lit: lit == Some(KeySpot::Confirm) && !disabled,
            disabled: *disabled,
            focus: false,
            sign: None,
            label,
            key: Some(Act::ListAccept),
        });
    }
    if let Some(rect) = place.cancel {
        pen.solid(Solid {
            rect,
            kind: Fill::Secondary,
            surface,
            lit: lit == Some(KeySpot::Cancel),
            disabled: false,
            focus: false,
            sign: None,
            label: t(Text::Cancel),
            key: Some(Act::CommonCancel),
        });
    }
}
