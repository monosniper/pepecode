//! Всплывающая поверхность записи вкладки "Клавиши" у плашки (`Elevation::Low`, ширина 360):
//! имя действия, его плашки с плашкой записи и "+", строка итога со значком, кнопки "Отмена" и
//! основная с клавишами. Список под ней не двигается.

use super::Spot;
use super::keys::{KeyChipView, KeySpot};
use crate::draw::base::{
    Face, Painter, Rect,
    kit::{
        Area, Canvas, ChipLook, Elevation, Fill, Ghost, Icon, KEY_CHIP, KeyChip, Role, Size, Solid,
        Target, anchor,
    },
    size,
};
use crate::keys::Act;
use crate::text::{Text, t};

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
pub(crate) const CHIP_GAP: f32 = 6.0;
pub(crate) const ADD: f32 = 24.0;
/// Промежуток между значком итога и текстом.
pub(crate) const SIGN_GAP: f32 = 8.0;

/// Всплывающая поверхность записи.
pub struct KeyPopup {
    /// Строка списка, у которой поверхность, и плашка в ней; `None` - у "+" строки.
    pub line: usize,
    pub chip: Option<usize>,
    pub name: String,
    /// Плашки действия; на месте записываемой - плашка записи (`ChipLook::Record`).
    pub chips: Vec<KeyChipView>,
    /// Выбранная клавишами плашка, `chips.len()` - "+"; `None` - идёт запись.
    pub focus: Option<usize>,
    pub verdict: Option<Verdict>,
    /// Кнопки видны (идёт запись или назначение ждёт ответа).
    pub buttons: bool,
    /// Основная кнопка: надпись и отключена ли; `None` - только "Отмена".
    pub main: Option<(String, bool)>,
}

/// Строка итога записи.
pub struct Verdict {
    pub tone: VerdictTone,
    pub text: String,
    /// Мелкая строка под итогом; пустая - её нет.
    pub note: String,
}

/// Вид строки итога.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerdictTone {
    /// Подсказка без значка цветом `dim`.
    Hint,
    /// Свободно: `check` цветом `success`.
    Free,
    /// Столкновение или перекрытие: `warning`.
    Warn,
    /// Запрет: `error`, текст красный.
    Error,
}

fn spot(spot: KeySpot) -> Target {
    Target::Form(Spot::Keys(spot))
}

impl Painter {
    /// Строки итога `verdict`, перенесённые по словам в ширину поверхности.
    fn verdict_lines(&mut self, verdict: &Verdict, scale: f32) -> Vec<String> {
        let sign = match verdict.tone {
            VerdictTone::Hint => 0.0,
            _ => Size::S16.width(scale) + SIGN_GAP * scale,
        };
        let room = (WIDTH - 2.0 * PAD) * scale - sign;
        let mut lines = vec![String::new()];
        let mut used = 0.0;
        for word in verdict.text.split_inclusive(' ') {
            let wide = self.measure(Face::Body, word, scale);
            if used + wide > room && !lines.last().is_some_and(String::is_empty) {
                lines.push(String::new());
                used = 0.0;
            }
            lines.last_mut().expect("строк хотя бы одна").push_str(word);
            used += wide;
        }

        lines
    }

    /// Высота поверхности `popup` с `lines` строками итога.
    fn popup_height(popup: &KeyPopup, lines: usize, scale: f32) -> usize {
        let verdict = popup.verdict.as_ref().map_or(0.0, |verdict| {
            let note = if verdict.note.is_empty() { 0.0 } else { NOTE };
            VERDICT_GAP + VERDICT * lines as f32 + note
        });
        let buttons = if popup.buttons {
            BUTTONS_GAP + BUTTON
        } else {
            0.0
        };

        size(2.0 * PAD + NAME + CHIPS + verdict + buttons, scale)
    }

    /// Рисует поверхность `popup` под точкой `at` (не влезает в `area` - над строкой).
    pub(super) fn keys_popup(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        popup: &KeyPopup,
        at: (f64, f64),
        area: Area,
    ) {
        let theme = self.theme;
        let lines = (popup.verdict.as_ref())
            .map_or_else(Vec::new, |verdict| self.verdict_lines(verdict, scale));
        let height = Self::popup_height(popup, lines.len(), scale);
        let away = (4.0 * scale) as i32;
        let rect = anchor(
            scale,
            at,
            (WIDTH * scale, height),
            area,
            (away, 8.0 * scale),
        );
        self.float(canvas, scale, rect, Elevation::Low);
        let surface = theme.raised;
        let pad = PAD * scale;
        let left = rect.left + pad;
        let mut y = rect.top + pad as i32;
        let name_top = Face::Caption.centered(y, size(NAME, scale), scale);
        let room = rect.width - 2.0 * pad;
        let name = self
            .fit(Face::Caption, &popup.name, room, scale)
            .into_owned();
        self.write(
            canvas,
            scale,
            Face::Caption,
            &name,
            (left, name_top),
            theme.dim,
        );
        y += size(NAME, scale) as i32;
        let chip_top = y + (size(CHIPS, scale) as i32 - size(KEY_CHIP, scale) as i32) / 2;
        let mut x = left;
        for (at, chip) in popup.chips.iter().enumerate() {
            let look = match popup.focus == Some(at) {
                true => ChipLook::Focus,
                false => chip.look,
            };
            let removable = !matches!(look, ChipLook::Record | ChipLook::Fixed);
            let chip = KeyChip {
                label: &chip.label,
                look,
                at: (x, chip_top),
                under: surface,
                target: Some(spot(KeySpot::PopupChip(at))),
                remove: removable.then_some(spot(KeySpot::PopupRemove(at))),
                tip: chip.tip.as_deref(),
            };
            x += self.key_chip(canvas, scale, chip) + CHIP_GAP * scale;
        }
        let add = Rect {
            left: x,
            top: chip_top,
            width: ADD * scale,
            height: size(ADD, scale),
        };
        if popup.focus == Some(popup.chips.len()) {
            self.focus_ring(canvas, scale, add, 4.0 * scale, surface);
        }
        let ghost = Ghost {
            rect: add,
            radius: 4.0,
            surface,
            target: spot(KeySpot::PopupAdd),
            role: Role::Button,
            disabled: false,
        };
        self.icon_button(canvas, scale, (Icon::Plus, theme.dim), ghost, false);
        let tip = crate::draw::base::Tip::Button {
            name: t(Text::AddStroke),
            act: None,
        };
        self.tip(spot(KeySpot::PopupAdd), tip);
        y += size(CHIPS, scale) as i32;
        if let Some(verdict) = &popup.verdict {
            y += (VERDICT_GAP * scale) as i32;
            let line = size(VERDICT, scale);
            let sign = match verdict.tone {
                VerdictTone::Hint => None,
                VerdictTone::Free => Some((Icon::Check, theme.success)),
                VerdictTone::Warn => Some((Icon::Warning, theme.warning)),
                VerdictTone::Error => Some((Icon::Error, theme.error)),
            };
            let mut x = left;
            if let Some((sign, color)) = sign {
                let at = (x, Size::S16.top(y, line, scale));
                self.icons.draw(canvas, scale, sign, Size::S16, at, color);
                x += Size::S16.width(scale) + SIGN_GAP * scale;
            }
            let color = match verdict.tone {
                VerdictTone::Hint => theme.dim,
                VerdictTone::Error => theme.error,
                VerdictTone::Free | VerdictTone::Warn => theme.text,
            };
            let room = rect.right() - pad - x;
            for text in &lines {
                let at = (x, Face::Body.centered(y, line, scale));
                self.write(canvas, scale, Face::Body, text, at, color);
                y += line as i32;
            }
            if !verdict.note.is_empty() {
                let tall = size(NOTE, scale);
                let note = self
                    .fit(Face::Caption, &verdict.note, room, scale)
                    .into_owned();
                let at = (x, Face::Caption.centered(y, tall, scale));
                self.write(canvas, scale, Face::Caption, &note, at, theme.dim);
                y += tall as i32;
            }
        }
        if !popup.buttons {
            return;
        }
        y += (BUTTONS_GAP * scale) as i32;
        let mut right = rect.right() - pad;
        if let Some((label, disabled)) = &popup.main {
            let act = Some(Act::ListAccept);
            let width = self.solid_width(scale, BUTTON, (None, label, act));
            right -= width;
            let main = Solid {
                rect: Rect {
                    left: right,
                    top: y,
                    width,
                    height: size(BUTTON, scale),
                },
                kind: Fill::Primary,
                surface,
                target: spot(KeySpot::Confirm),
                disabled: *disabled,
                focus: false,
                sign: None,
                label,
                key: act,
            };
            self.solid(canvas, scale, main);
            right -= 8.0 * scale;
        }
        let label = t(Text::Cancel);
        let act = Some(Act::CommonCancel);
        let width = self.solid_width(scale, BUTTON, (None, label, act));
        let cancel = Solid {
            rect: Rect {
                left: right - width,
                top: y,
                width,
                height: size(BUTTON, scale),
            },
            kind: Fill::Secondary,
            surface,
            target: spot(KeySpot::Cancel),
            disabled: false,
            focus: false,
            sign: None,
            label,
            key: act,
        };
        self.solid(canvas, scale, cancel);
    }
}
