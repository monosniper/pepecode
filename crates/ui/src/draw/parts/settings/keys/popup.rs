//! Окошко записи сочетания у плашки строки: место, итог, плашки, кнопки.

use super::key_row_layout;
use crate::{
    draw::{
        ChipState, Face, FloatingShape, Icon, PixelRect, Rect, Size,
        fonts::face::line_height,
        parts::{
            FilledButton, FilledButtonKind, GhostButton, KEY_CHIP_HEIGHT, KeyChip, Painter,
            anchor_by,
            settings::{
                keys::view::{
                    CHIP_GAP, KeyChipView, KeyLineView, KeySpot, KeysView, column, pinned, plan,
                },
                layout::SettingsColumns,
            },
        },
    },
    keys::KeyAction,
    text::{UiText, t},
};

/// Точка экрана настроек, у которой встаёт окошко записи; `None` - её строки нет.
pub(super) fn anchor(
    painter: &Painter,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    body: usize,
) -> Option<(f64, f64)> {
    let popup = view.popup.as_ref()?;
    let ui = painter.style.scale.ui;
    let (places, _) = plan(view, ui);
    let KeyLineView::Act(row) = view.lines.get(popup.line)? else {
        return None;
    };
    let (top, _) = *places.get(popup.line)?;
    let place = key_row_layout(painter, row, column(frame, ui), top - scroll);
    let gap = CHIP_GAP * ui;
    let below = |x: f32| {
        (
            f64::from(x),
            f64::from(place.chip_top) + f64::from(KEY_CHIP_HEIGHT * ui),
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

/// Строки итога по ширине окошка.
fn verdict_lines(painter: &Painter, text: &str, tone: CheckTone) -> Vec<String> {
    let ui = painter.style.scale.ui;
    let icon = match tone {
        CheckTone::Hint => 0.0,
        _ => painter.style.scale.icon(Size::S16) + SIGN_GAP * ui,
    };
    let room = (WIDTH - 2.0 * PAD) * ui - icon;
    let mut lines = vec![String::new()];
    let mut used = 0.0;
    for word in text.split_inclusive(' ') {
        let wide = painter.width(Face::Body, word);
        if used + wide > room && !lines.last().is_some_and(String::is_empty) {
            lines.push(String::new());
            used = 0.0;
        }
        lines.last_mut().expect("строк хотя бы одна").push_str(word);
        used += wide;
    }

    lines
}

/// Место окошка записи на экране настроек `(width, height)` и строки итога.
fn popup_rect(
    painter: &Painter,
    popup: &RecordPopup,
    at: (f64, f64),
    (width, height): (f32, usize),
) -> (Rect, Vec<String>) {
    let ui = painter.style.scale.ui;
    let lines = (popup.verdict.as_ref()).map_or_else(Vec::new, |verdict| {
        verdict_lines(painter, &verdict.text, verdict.tone)
    });
    let verdict = popup.verdict.as_ref().map_or(0.0, |verdict| {
        let note = if verdict.note.is_empty() { 0.0 } else { NOTE };
        VERDICT_GAP + VERDICT * lines.len() as f32 + note
    });
    let buttons = if popup.buttons {
        BUTTONS_GAP + BUTTON
    } else {
        0.0
    };
    let tall = painter
        .style
        .scale
        .size(2.0 * PAD + NAME + CHIPS + verdict + buttons);
    let away = (4.0 * ui) as i32;
    let whole = PixelRect {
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

/// Места частей окошка записи: плашки, "+", кнопки.
struct RecordPopupLayout {
    /// Плашка, её крестик и нажимается ли она.
    chips: Vec<(Rect, Option<Rect>, bool)>,
    add: Rect,
    confirm: Option<Rect>,
    cancel: Option<Rect>,
}

fn record_popup_layout(
    painter: &Painter,
    popup: &RecordPopup,
    rect: Rect,
    lines: usize,
) -> RecordPopupLayout {
    let (ui, sc) = (painter.style.scale.ui, painter.style.scale);
    let pad = PAD * ui;
    let left = rect.left + pad;
    let mut y = rect.top + pad as i32;
    y += sc.size(NAME) as i32;
    let chip_top = y + (sc.size(CHIPS) as i32 - sc.size(KEY_CHIP_HEIGHT) as i32) / 2;
    let mut x = left;
    let mut chips = Vec::new();
    for (at, chip) in popup.chips.iter().enumerate() {
        let state = popup_look(popup, at, chip.state);
        let removable = !matches!(state, ChipState::Recording | ChipState::Fixed);
        let shown = KeyChip {
            label: &chip.label,
            state,
            at: (x, chip_top),
            surface: 0,
            hovered: false,
            remove_hovered: false,
            removable,
        };
        let width = shown.width(painter);
        let whole = Rect {
            left: x,
            top: chip_top,
            width,
            height: sc.size(KEY_CHIP_HEIGHT),
        };
        let pressed = !matches!(state, ChipState::Recording | ChipState::Fixed);
        chips.push((whole, shown.remove_button(painter), pressed));
        x += width + CHIP_GAP * ui;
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
        let height = sc.size(BUTTON);
        if let Some((label, _)) = &popup.confirm {
            let width = painter.solid_width(BUTTON, (None, label, Some(KeyAction::ListAccept)));
            right -= width;
            confirm = Some(Rect {
                left: right,
                top: y,
                width,
                height,
            });
            right -= 8.0 * ui;
        }
        let label = t(UiText::Cancel);
        let width = painter.solid_width(BUTTON, (None, label, Some(KeyAction::CommonCancel)));
        cancel = Some(Rect {
            left: right - width,
            top: y,
            width,
            height,
        });
    }

    RecordPopupLayout {
        chips,
        add,
        confirm,
        cancel,
    }
}

fn popup_look(popup: &RecordPopup, at: usize, style: ChipState) -> ChipState {
    match popup.focus == Some(at) {
        true => ChipState::Focus,
        false => style,
    }
}

/// Что под точкой экрана настроек `at` в окошке записи; `Some(None)` - пустое место окошка,
/// нажатия оно не пропускает.
pub(in super::super) fn popup_under(
    painter: &Painter,
    (frame, width, height): (SettingsColumns, f32, usize),
    view: &KeysView,
    scroll: f32,
    at: (f64, f64),
) -> Option<Option<KeySpot>> {
    let popup = view.popup.as_ref()?;
    let body = frame.body as usize;
    let anchor = anchor(painter, frame, (view, scroll), body)?;
    let (rect, lines) = popup_rect(painter, popup, anchor, (width, height));
    if !rect.contains(at) {
        return None;
    }
    let place = record_popup_layout(painter, popup, rect, lines.len());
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

pub(super) fn paint_popup(
    painter: &mut Painter,
    popup: &RecordPopup,
    at: (f64, f64),
    (width, height): (f32, usize),
    hovered: Option<KeySpot>,
) {
    let theme = painter.style.theme;
    let (ui, sc) = (painter.style.scale.ui, painter.style.scale);
    let (rect, lines) = popup_rect(painter, popup, at, (width, height));
    let place = record_popup_layout(painter, popup, rect, lines.len());
    painter.float(rect, FloatingShape::Popup);
    let surface = theme.raised;
    let pad = PAD * ui;
    let left = rect.left + pad;
    let mut y = rect.top + pad as i32;
    let name_top = sc.centered(Face::Caption, y, sc.size(NAME));
    let room = rect.width - 2.0 * pad;
    let name = painter.fonts.fit(Face::Caption, &popup.name, room, sc);
    painter.out.text(&name, (left, name_top), theme.dim);
    y += sc.size(NAME) as i32;
    for (at, (chip, (whole, ..))) in popup.chips.iter().zip(&place.chips).enumerate() {
        let state = popup_look(popup, at, chip.state);
        let removable = !matches!(state, ChipState::Recording | ChipState::Fixed);
        let shown = KeyChip {
            label: &chip.label,
            state,
            at: (whole.left, whole.top),
            surface,
            hovered: matches!(hovered, Some(KeySpot::PopupChip(it) | KeySpot::PopupRemove(it)) if it == at),
            remove_hovered: hovered == Some(KeySpot::PopupRemove(at)),
            removable,
        };
        shown.paint(painter);
    }
    if popup.focus == Some(popup.chips.len()) {
        painter.focus_ring(place.add, 4.0 * ui, surface);
    }
    let ghost = GhostButton {
        rect: place.add,
        radius: 4.0,
        surface,
        hovered: hovered == Some(KeySpot::PopupAdd),
        is_on: false,
        disabled: false,
    };
    painter.icon_button((Icon::Plus, theme.dim), ghost);
    y += sc.size(CHIPS) as i32;
    if let Some(verdict) = &popup.verdict {
        y += (VERDICT_GAP * ui) as i32;
        let line = sc.size(VERDICT);
        let icon = match verdict.tone {
            CheckTone::Hint => None,
            CheckTone::Free => Some((Icon::Check, theme.success)),
            CheckTone::Warn => Some((Icon::Warning, theme.warning)),
            CheckTone::Error => Some((Icon::Error, theme.error)),
        };
        let mut x = left;
        if let Some((sign, color)) = icon {
            painter.icon(sign, Size::S16, (x, y, line), color);
            x += sc.icon(Size::S16) + SIGN_GAP * ui;
        }
        let color = match verdict.tone {
            CheckTone::Hint => theme.dim,
            CheckTone::Error => theme.error,
            CheckTone::Free | CheckTone::Warn => theme.text,
        };
        let room = rect.right() - pad - x;
        for text in &lines {
            let at = (x, sc.centered(Face::Body, y, line));
            painter.write(Face::Body, text, at, color);
            y += line as i32;
        }
        if !verdict.note.is_empty() {
            let tall = sc.size(NOTE);
            let note = painter.fonts.fit(Face::Caption, &verdict.note, room, sc);
            let at = (x, sc.centered(Face::Caption, y, tall));
            painter.out.text(&note, at, theme.dim);
        }
    }
    if let (Some((label, disabled)), Some(rect)) = (&popup.confirm, place.confirm) {
        painter.solid(FilledButton {
            rect,
            kind: FilledButtonKind::Primary,
            surface,
            hovered: hovered == Some(KeySpot::Confirm) && !disabled,
            disabled: *disabled,
            focus: false,
            icon: None,
            label,
            key: Some(KeyAction::ListAccept),
        });
    }
    if let Some(rect) = place.cancel {
        painter.solid(FilledButton {
            rect,
            kind: FilledButtonKind::Secondary,
            surface,
            hovered: hovered == Some(KeySpot::Cancel),
            disabled: false,
            focus: false,
            icon: None,
            label: t(UiText::Cancel),
            key: Some(KeyAction::CommonCancel),
        });
    }
}

/// Ширина, поля, высота строки имени, ряда плашек, итога и пояснения, кнопок; промежутки.
pub(crate) const WIDTH: f32 = 360.0;
pub(crate) const PAD: f32 = 12.0;
pub(crate) const NAME: f32 = 20.0;
pub(crate) const CHIPS: f32 = 32.0;
pub(crate) const VERDICT: f32 = 20.0;
pub(crate) const NOTE: f32 = 16.0;
pub(crate) const BUTTON: f32 = 28.0;
pub(crate) const VERDICT_GAP: f32 = 8.0;
pub(crate) const BUTTONS_GAP: f32 = 12.0;
pub(crate) const ADD: f32 = 24.0;
/// Промежуток между значком итога и текстом.
pub(crate) const SIGN_GAP: f32 = 8.0;

/// Окошко записи сочетания.
pub struct RecordPopup {
    /// Строка списка, у которой окошко, и плашка в ней; `None` - у "+" строки.
    pub line: usize,
    pub chip: Option<usize>,
    pub name: String,
    /// Плашки действия; на месте записываемой - плашка записи (`ChipState::Recording`).
    pub chips: Vec<KeyChipView>,
    /// Выбранная клавишами плашка, `chips.len()` - "+"; `None` - идёт запись.
    pub focus: Option<usize>,
    pub verdict: Option<ShortcutCheckView>,
    /// Кнопки видны (идёт запись или назначение ждёт ответа).
    pub buttons: bool,
    /// Основная кнопка: надпись и отключена ли; `None` - только "Отмена".
    pub confirm: Option<(String, bool)>,
}

/// Строка итога записи.
pub struct ShortcutCheckView {
    pub tone: CheckTone,
    pub text: String,
    /// Мелкая строка под итогом; пустая - её нет.
    pub note: String,
}

/// Вид строки итога.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckTone {
    /// Подсказка без значка цветом `dim`.
    Hint,
    /// Свободно: `check` цветом `success`.
    Free,
    /// Столкновение или перекрытие: `warning`.
    Warn,
    /// Запрет: `error`, текст красный.
    Error,
}
