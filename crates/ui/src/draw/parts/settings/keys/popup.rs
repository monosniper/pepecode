//! Окошко записи сочетания у плашки строки: где оно стоит, что в нём под указателем и как рисуется.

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
                    CHIP_GAP, KeyChipView, KeyLineView, KeySpot, KeysView, column_edges,
                    header_height, line_rows,
                },
                layout::SettingsColumns,
            },
        },
    },
    keys::KeyAction,
    text::{UiText, t},
};

/// Точка экрана настроек, у которой встаёт окошко записи; `None`, если его строки в списке нет.
pub(super) fn anchor(
    painter: &Painter,
    frame: SettingsColumns,
    (view, scroll): (&KeysView, f32),
    body: usize,
) -> Option<(f64, f64)> {
    let popup = view.popup.as_ref()?;
    let ui = painter.style.scale.ui;
    let (rows, _) = line_rows(view, ui);
    let KeyLineView::Act(row) = view.lines.get(popup.line)? else {
        return None;
    };
    let (line_top, _) = *rows.get(popup.line)?;
    let layout = key_row_layout(painter, row, column_edges(frame, ui), line_top - scroll);
    let gap = CHIP_GAP * ui;
    let below_chip = |x: f32| {
        (
            f64::from(x),
            f64::from(layout.chip_top) + f64::from(KEY_CHIP_HEIGHT * ui),
        )
    };
    let anchor = match popup.chip {
        Some(chip) => {
            let chips_before: f32 = layout
                .widths
                .iter()
                .take(chip)
                .map(|width| width + gap)
                .sum();
            below_chip(layout.chips_left + chips_before)
        }
        None => below_chip(layout.buttons_left),
    };
    let list_top = body + header_height(ui) as usize;

    Some((anchor.0, anchor.1 + list_top as f64))
}

/// Переносит текст итога на строки по ширине окошка.
fn verdict_lines(painter: &Painter, text: &str, tone: CheckTone) -> Vec<String> {
    let ui = painter.style.scale.ui;
    let icon_width = match tone {
        CheckTone::Hint => 0.0,
        _ => painter.style.scale.icon(Size::S16) + ICON_GAP * ui,
    };
    let max_width = (WIDTH - 2.0 * PAD) * ui - icon_width;
    let mut lines = vec![String::new()];
    let mut line_width = 0.0;
    for word in text.split_inclusive(' ') {
        let word_width = painter.width(Face::Body, word);
        if line_width + word_width > max_width && !lines.last().is_some_and(String::is_empty) {
            lines.push(String::new());
            line_width = 0.0;
        }
        lines.last_mut().expect("строк хотя бы одна").push_str(word);
        line_width += word_width;
    }

    lines
}

/// Место окошка записи на экране настроек размера `(width, height)` и строки итога в нём.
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
    let verdict_height = popup.verdict.as_ref().map_or(0.0, |verdict| {
        let note_height = if verdict.note.is_empty() { 0.0 } else { NOTE };
        VERDICT_GAP + VERDICT * lines.len() as f32 + note_height
    });
    let buttons_height = if popup.buttons {
        BUTTONS_GAP + BUTTON
    } else {
        0.0
    };
    let popup_height = painter
        .style
        .scale
        .size(2.0 * PAD + NAME + CHIPS + verdict_height + buttons_height);
    let offset = (4.0 * ui) as i32;
    let screen = PixelRect {
        left: 0,
        top: 0,
        width: width as usize,
        height,
    };
    let rect = anchor_by(
        line_height(ui),
        at,
        (WIDTH * ui, popup_height),
        screen,
        (offset, 8.0 * ui),
    );

    (rect, lines)
}

/// Раскладка окошка записи: плашки, "+" и кнопки.
struct RecordPopupLayout {
    /// Плашка, её крестик и можно ли её нажать.
    chips: Vec<(Rect, Option<Rect>, bool)>,
    add: Rect,
    confirm: Option<Rect>,
    cancel: Option<Rect>,
}

fn record_popup_layout(
    painter: &Painter,
    popup: &RecordPopup,
    rect: Rect,
    line_count: usize,
) -> RecordPopupLayout {
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let padding = PAD * ui;
    let left = rect.left + padding;
    let mut next_top = rect.top + padding as i32;
    next_top += scale.size(NAME) as i32;
    let chip_top = next_top + (scale.size(CHIPS) as i32 - scale.size(KEY_CHIP_HEIGHT) as i32) / 2;
    let mut chip_left = left;
    let mut chips = Vec::new();
    for (index, chip) in popup.chips.iter().enumerate() {
        let state = chip_state(popup, index, chip.state);
        let is_editable = !matches!(state, ChipState::Recording | ChipState::Fixed);
        let key_chip = KeyChip {
            label: &chip.label,
            state,
            at: (chip_left, chip_top),
            surface: 0,
            hovered: false,
            remove_hovered: false,
            removable: is_editable,
        };
        let width = key_chip.width(painter);
        let chip_rect = Rect {
            left: chip_left,
            top: chip_top,
            width,
            height: scale.size(KEY_CHIP_HEIGHT),
        };
        let is_pressable = !matches!(state, ChipState::Recording | ChipState::Fixed);
        chips.push((chip_rect, key_chip.remove_button(painter), is_pressable));
        chip_left += width + CHIP_GAP * ui;
    }
    let add = Rect {
        left: chip_left,
        top: chip_top,
        width: ADD * ui,
        height: scale.size(ADD),
    };
    next_top += scale.size(CHIPS) as i32;
    if let Some(verdict) = &popup.verdict {
        next_top += (VERDICT_GAP * ui) as i32;
        next_top += (line_count * scale.size(VERDICT)) as i32;
        if !verdict.note.is_empty() {
            next_top += scale.size(NOTE) as i32;
        }
    }
    let (mut confirm, mut cancel) = (None, None);
    if popup.buttons {
        next_top += (BUTTONS_GAP * ui) as i32;
        let mut right = rect.right() - padding;
        let height = scale.size(BUTTON);
        if let Some((label, _)) = &popup.confirm {
            let width = painter.solid_width(BUTTON, (None, label, Some(KeyAction::ListAccept)));
            right -= width;
            confirm = Some(Rect {
                left: right,
                top: next_top,
                width,
                height,
            });
            right -= 8.0 * ui;
        }
        let label = t(UiText::Cancel);
        let width = painter.solid_width(BUTTON, (None, label, Some(KeyAction::CommonCancel)));
        cancel = Some(Rect {
            left: right - width,
            top: next_top,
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

fn chip_state(popup: &RecordPopup, index: usize, state: ChipState) -> ChipState {
    match popup.focus == Some(index) {
        true => ChipState::Focus,
        false => state,
    }
}

/// Что в окошке записи под точкой `at` экрана настроек. `None` - точка мимо окошка, `Some(None)` -
/// пустое место окошка: нажатия оно дальше не пропускает.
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
    let layout = record_popup_layout(painter, popup, rect, lines.len());
    if layout.confirm.is_some_and(|rect| rect.contains(at)) {
        return Some(Some(KeySpot::Confirm));
    }
    if layout.cancel.is_some_and(|rect| rect.contains(at)) {
        return Some(Some(KeySpot::Cancel));
    }
    if layout.add.contains(at) {
        return Some(Some(KeySpot::PopupAdd));
    }
    for (index, (chip_rect, remove_button, is_pressable)) in layout.chips.iter().enumerate().rev() {
        if remove_button.is_some_and(|rect| rect.contains(at)) {
            return Some(Some(KeySpot::PopupRemove(index)));
        }
        if *is_pressable && chip_rect.contains(at) {
            return Some(Some(KeySpot::PopupChip(index)));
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
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let (rect, lines) = popup_rect(painter, popup, at, (width, height));
    let layout = record_popup_layout(painter, popup, rect, lines.len());
    painter.float(rect, FloatingShape::Popup);
    let surface = theme.raised;
    let padding = PAD * ui;
    let left = rect.left + padding;
    let mut next_top = rect.top + padding as i32;
    let name_top = scale.centered(Face::Caption, next_top, scale.size(NAME));
    let max_width = rect.width - 2.0 * padding;
    let name = painter
        .fonts
        .fit(Face::Caption, &popup.name, max_width, scale);
    painter.out.text(&name, (left, name_top), theme.dim);
    next_top += scale.size(NAME) as i32;
    for (index, (chip, (chip_rect, ..))) in popup.chips.iter().zip(&layout.chips).enumerate() {
        let state = chip_state(popup, index, chip.state);
        let is_removable = !matches!(state, ChipState::Recording | ChipState::Fixed);
        let key_chip = KeyChip {
            label: &chip.label,
            state,
            at: (chip_rect.left, chip_rect.top),
            surface,
            hovered: matches!(hovered, Some(KeySpot::PopupChip(hovered_chip) | KeySpot::PopupRemove(hovered_chip)) if hovered_chip == index),
            remove_hovered: hovered == Some(KeySpot::PopupRemove(index)),
            removable: is_removable,
        };
        key_chip.paint(painter);
    }
    if popup.focus == Some(popup.chips.len()) {
        painter.focus_ring(layout.add, 4.0 * ui, surface);
    }
    let ghost = GhostButton {
        rect: layout.add,
        radius: 4.0,
        surface,
        hovered: hovered == Some(KeySpot::PopupAdd),
        is_on: false,
        disabled: false,
    };
    painter.icon_button((Icon::Plus, theme.dim), ghost);
    next_top += scale.size(CHIPS) as i32;
    if let Some(verdict) = &popup.verdict {
        next_top += (VERDICT_GAP * ui) as i32;
        let line_height = scale.size(VERDICT);
        let icon = match verdict.tone {
            CheckTone::Hint => None,
            CheckTone::Free => Some((Icon::Check, theme.success)),
            CheckTone::Warn => Some((Icon::Warning, theme.warning)),
            CheckTone::Error => Some((Icon::Error, theme.error)),
        };
        let mut text_left = left;
        if let Some((icon, color)) = icon {
            painter.icon(icon, Size::S16, (text_left, next_top, line_height), color);
            text_left += scale.icon(Size::S16) + ICON_GAP * ui;
        }
        let color = match verdict.tone {
            CheckTone::Hint => theme.dim,
            CheckTone::Error => theme.error,
            CheckTone::Free | CheckTone::Warn => theme.text,
        };
        let max_width = rect.right() - padding - text_left;
        for text in &lines {
            let at = (text_left, scale.centered(Face::Body, next_top, line_height));
            painter.write(Face::Body, text, at, color);
            next_top += line_height as i32;
        }
        if !verdict.note.is_empty() {
            let note_height = scale.size(NOTE);
            let note = painter
                .fonts
                .fit(Face::Caption, &verdict.note, max_width, scale);
            let at = (
                text_left,
                scale.centered(Face::Caption, next_top, note_height),
            );
            painter.out.text(&note, at, theme.dim);
        }
    }
    if let (Some((label, is_disabled)), Some(rect)) = (&popup.confirm, layout.confirm) {
        painter.solid(FilledButton {
            rect,
            kind: FilledButtonKind::Primary,
            surface,
            hovered: hovered == Some(KeySpot::Confirm) && !is_disabled,
            disabled: *is_disabled,
            focus: false,
            icon: None,
            label,
            key: Some(KeyAction::ListAccept),
        });
    }
    if let Some(rect) = layout.cancel {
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

/// Размеры при масштабе 1: ширина, поля, высота имени, ряда плашек, строки итога, пояснения и
/// кнопок, промежутки перед итогом и кнопками, сторона "+".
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
pub(crate) const ICON_GAP: f32 = 8.0;

/// Что показывает окошко записи сочетания.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordPopup {
    /// Строка списка и плашка в ней, у которых стоит окошко; `None` - оно стоит у "+" строки.
    pub line: usize,
    pub chip: Option<usize>,
    pub name: String,
    /// Плашки действия. На месте записываемой - плашка записи (`ChipState::Recording`).
    pub chips: Vec<KeyChipView>,
    /// Плашка, выбранная клавишами; `chips.len()` - выбран "+", `None` - идёт запись.
    pub focus: Option<usize>,
    pub verdict: Option<ShortcutCheckView>,
    /// Видны ли кнопки: они есть, пока идёт запись или назначение ждёт ответа.
    pub buttons: bool,
    /// Основная кнопка: надпись и отключена ли; `None` - есть только "Отмена".
    pub confirm: Option<(String, bool)>,
}

/// Итог записи.
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutCheckView {
    pub tone: CheckTone,
    pub text: String,
    /// Мелкая строка под итогом. Если пустая, её нет.
    pub note: String,
}

/// Чем кончилась проверка сочетания: от этого зависят значок и цвет итога.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckTone {
    /// Подсказка: без значка, цветом `dim`.
    Hint,
    /// Сочетание свободно: `check` цветом `success`.
    Free,
    /// Сочетание занято или перекрывает другое: `warning`.
    Warn,
    /// Такое сочетание назначить нельзя: `error`, текст красный.
    Error,
}
