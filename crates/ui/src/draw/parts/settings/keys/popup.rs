//! Окошко записи сочетания у плашки строки: где оно стоит, что в нём под указателем и как рисуется.

use super::key_row_layout;
use crate::{
    draw::{
        ChipState, Face, Fit, FloatingShape, Icon, Label, Paragraph, PixelRect, Rect, Size,
        parts::{
            FilledButton, FilledButtonKind, GhostButton, KEY_CHIP_HEIGHT, KeyChip, Painter,
            anchor_by,
            button::narrowed,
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

/// Текст итога, перенесённый по ширине окошка `width`, не выше `max_height`; место ему ставит
/// `paint_popup`.
fn verdict_label(
    painter: &Painter,
    verdict: &ShortcutCheckView,
    (width, max_height): (f32, usize),
) -> Label {
    let scale = painter.style.scale;
    let icon_width = match verdict.tone {
        CheckTone::Hint => 0.0,
        _ => scale.icon(Size::S16) + painter.scaled(ICON_GAP),
    };
    let frame = Rect {
        left: 0.0,
        top: 0,
        width: width - painter.scaled(2.0 * PAD) - icon_width,
        height: max_height,
    };
    let runs = [(Face::Body, &*verdict.text)];
    let paragraph = Paragraph::new(&runs).with_row_height(scale.size(VERDICT));

    let label = (painter.fonts).paragraph(paragraph, frame, Fit::Wrap, scale);

    label.in_own_height()
}

/// Место окошка записи на экране настроек размера `(width, height)` и текст итога в нём.
fn popup_rect(
    painter: &Painter,
    popup: &RecordPopup,
    at: (f64, f64),
    (width, height): (f32, usize),
) -> (Rect, Option<Label>) {
    let ui = painter.style.scale.ui;
    let verdict_height = popup.verdict.as_ref().map_or(0.0, |verdict| {
        let note_height = if verdict.note.is_empty() { 0.0 } else { NOTE };
        VERDICT_GAP + note_height
    });
    let buttons_height = if popup.buttons {
        BUTTONS_GAP + BUTTON
    } else {
        0.0
    };
    let scale = painter.style.scale;
    let popup_height = scale.size(2.0 * PAD + NAME + CHIPS + verdict_height + buttons_height);
    let popup_width = (WIDTH * ui).min(width - 2.0 * MARGIN * ui).max(1.0);
    let max_text_height = (height.saturating_sub(popup_height)).max(scale.size(VERDICT));
    let text = (popup.verdict.as_ref())
        .map(|verdict| verdict_label(painter, verdict, (popup_width, max_text_height)));
    let popup_height = popup_height + text.as_ref().map_or(0, Label::height);
    let offset = (4.0 * ui) as i32;
    let screen = PixelRect {
        left: 0,
        top: 0,
        width: width as usize,
        height,
    };
    let rect = anchor_by(
        painter.style.line(),
        at,
        (popup_width, popup_height),
        screen,
        (offset, MARGIN * ui),
    );

    (rect, text)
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
    text_height: usize,
) -> RecordPopupLayout {
    let (ui, scale) = (painter.style.scale.ui, painter.style.scale);
    let padding = PAD * ui;
    let left = rect.left + padding;
    let mut next_top = rect.top + padding as i32;
    next_top += scale.size(NAME) as i32;
    let chip_top = next_top + (scale.size(CHIPS) as i32 - scale.size(KEY_CHIP_HEIGHT) as i32) / 2;
    let mut chip_left = left;
    let mut chips = Vec::new();
    let chip_gap = CHIP_GAP * ui;
    let key_chip = |index: usize, chip_left: f32, max_width: f32| {
        let chip = &popup.chips[index];
        let state = chip_state(popup, index, chip.state);

        KeyChip {
            label: &chip.label,
            state,
            at: (chip_left, chip_top),
            surface: 0,
            hovered: false,
            remove_hovered: false,
            removable: state != ChipState::Recording,
            max_width,
        }
    };
    // Плашкам достаётся ряд без "+" за ними.
    let room = rect.width - 2.0 * padding - (ADD * ui + chip_gap * popup.chips.len() as f32);
    let widths = (0..popup.chips.len())
        .map(|index| key_chip(index, 0.0, f32::INFINITY).width(painter))
        .collect();
    for (index, width) in narrowed(widths, room).into_iter().enumerate() {
        let key_chip = key_chip(index, chip_left, width);
        let chip_rect = Rect {
            left: chip_left,
            top: chip_top,
            width,
            height: scale.size(KEY_CHIP_HEIGHT),
        };
        let is_pressable = key_chip.state != ChipState::Recording;
        chips.push((chip_rect, key_chip.remove_button(painter), is_pressable));
        chip_left += width + chip_gap;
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
        next_top += text_height as i32;
        if !verdict.note.is_empty() {
            next_top += scale.size(NOTE) as i32;
        }
    }
    let (mut confirm, mut cancel) = (None, None);
    if popup.buttons {
        next_top += (BUTTONS_GAP * ui) as i32;
        let mut right = rect.right() - padding;
        let height = scale.size(BUTTON);
        let button_width = |label, key| painter.solid_width(BUTTON, (None, label, Some(key)));
        let confirm_width = (popup.confirm.as_ref())
            .map_or(0.0, |(label, _)| button_width(label, KeyAction::ListAccept));
        let cancel_width = button_width(t(UiText::Cancel), KeyAction::CommonCancel);
        let room = right - left - 8.0 * ui;
        let widths = narrowed(vec![confirm_width, cancel_width], room);
        if popup.confirm.is_some() {
            let width = widths[0];
            right -= width;
            confirm = Some(Rect {
                left: right,
                top: next_top,
                width,
                height,
            });
            right -= 8.0 * ui;
        }
        cancel = Some(Rect {
            left: right - widths[1],
            top: next_top,
            width: widths[1],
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

/// Что в окошке записи под точкой `at` экрана настроек. `None` - точка мимо окошка.
pub(in super::super) fn popup_under(
    painter: &Painter,
    (frame, width, height): (SettingsColumns, f32, usize),
    view: &KeysView,
    scroll: f32,
    at: (f64, f64),
) -> Option<KeySpot> {
    let popup = view.popup.as_ref()?;
    let body = frame.body as usize;
    let anchor = anchor(painter, frame, (view, scroll), body)?;
    let (rect, text) = popup_rect(painter, popup, anchor, (width, height));
    let text_height = text.as_ref().map_or(0, Label::height);
    if !rect.contains(at) {
        return None;
    }
    let layout = record_popup_layout(painter, popup, rect, text_height);
    if layout.confirm.is_some_and(|rect| rect.contains(at)) {
        return Some(KeySpot::Confirm);
    }
    if layout.cancel.is_some_and(|rect| rect.contains(at)) {
        return Some(KeySpot::Cancel);
    }
    if layout.add.contains(at) {
        return Some(KeySpot::PopupAdd);
    }
    for (index, (chip_rect, remove_button, is_pressable)) in layout.chips.iter().enumerate().rev() {
        if remove_button.is_some_and(|rect| rect.contains(at)) {
            return Some(KeySpot::PopupRemove(index));
        }
        if *is_pressable && chip_rect.contains(at) {
            return Some(KeySpot::PopupChip(index));
        }
    }

    Some(KeySpot::PopupBody)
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
    let (rect, text) = popup_rect(painter, popup, at, (width, height));
    let text_height = text.as_ref().map_or(0, Label::height);
    let layout = record_popup_layout(painter, popup, rect, text_height);
    painter.float(rect, FloatingShape::Popup);
    let surface = theme.raised;
    let padding = PAD * ui;
    let left = rect.left + padding;
    let mut next_top = rect.top + padding as i32;
    let right = rect.right() - padding;
    let name_row = ((left, right), next_top, scale.size(NAME));
    let name = (Face::Caption, &*popup.name);
    painter.write_row(name, name_row, Fit::CutEnd, theme.dim);
    next_top += scale.size(NAME) as i32;
    for (index, (chip, (chip_rect, ..))) in popup.chips.iter().zip(&layout.chips).enumerate() {
        let state = chip_state(popup, index, chip.state);
        let is_removable = state != ChipState::Recording;
        let key_chip = KeyChip {
            label: &chip.label,
            state,
            at: (chip_rect.left, chip_rect.top),
            surface,
            hovered: matches!(hovered, Some(KeySpot::PopupChip(hovered_chip) | KeySpot::PopupRemove(hovered_chip)) if hovered_chip == index),
            remove_hovered: hovered == Some(KeySpot::PopupRemove(index)),
            removable: is_removable,
            max_width: chip_rect.width,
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
        if let Some(text) = text {
            let text = text.moved_to((text_left, next_top));
            painter.out.text(&text, color);
            next_top += text_height as i32;
        }
        if !verdict.note.is_empty() {
            let row = ((text_left, right), next_top, scale.size(NOTE));
            let note = (Face::Caption, &*verdict.note);
            painter.write_row(note, row, Fit::CutEnd, theme.dim);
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
/// Поле между окошком и краем экрана настроек.
const MARGIN: f32 = 8.0;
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
