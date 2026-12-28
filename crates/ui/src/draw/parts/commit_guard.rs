//! Окошко над полем коммита: в индексе лежит сдвиг подмодуля. Называет подмодули, их записанный и
//! текущий коммиты и предлагает убрать их из индекса.

use super::{FilledButton, FilledButtonKind, GhostButton, Painter};
use crate::{
    draw::{Face, FloatingShape, Icon, PixelRect, Rect, Size},
    keys::KeyAction,
};

/// Размеры при масштабе 1: наименьшая ширина, шапка и ряд кнопок, поля содержимого, его ряды и промежутки.
const WIDTH: f32 = 480.0;
const HEAD: f32 = 36.0;
const PAD: f32 = 12.0;
const ICON_GAP: f32 = 8.0;
const LINE: f32 = 18.0;
const LINE_GAP: f32 = 4.0;
const NOTE: f32 = 16.0;
const NAME_PAD: f32 = 4.0;
const BUTTON: f32 = 24.0;
const BUTTON_PAD: f32 = 6.0;
const BUTTON_GAP: f32 = 4.0;
const QUIET_PAD: f32 = 8.0;
/// Наименьшее поле до края окна.
const MARGIN: f32 = 8.0;
/// Сколько подмодулей названо; остальные только посчитаны.
const MAX_SHOWN: usize = 6;

pub struct CommitGuard<'a> {
    pub title: &'a str,
    pub text: &'a str,
    /// Подмодули: путь и сдвиг.
    pub shifts: &'a [(String, String)],
    /// Подпись под списком, если подмодулей больше, чем названо.
    pub rest: &'a str,
    /// Пояснение и коммит, набранный как код, в конце; пустой - его нет.
    pub note: (&'a str, &'a str),
    /// Надписи кнопок в порядке `CommitGuardButton::ALL`.
    pub labels: [&'a str; 3],
    pub focus: CommitGuardButton,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitGuardButton {
    Cancel,
    /// Коммит со сдвигом.
    Commit,
    /// Убрать подмодуль из индекса.
    Unstage,
}

impl CommitGuardButton {
    pub const ALL: [CommitGuardButton; 3] = [
        CommitGuardButton::Cancel,
        CommitGuardButton::Commit,
        CommitGuardButton::Unstage,
    ];
}

/// Сколько из `count` подмодулей названо в окошке.
pub fn shown_shift_count(count: usize) -> usize {
    count.min(MAX_SHOWN)
}

/// Раскладка окошка в окне.
pub struct CommitGuardLayout {
    pub rect: Rect,
    /// Места кнопок в порядке `CommitGuardButton::ALL`.
    buttons: [Rect; 3],
    shows_key: bool,
}

impl CommitGuardLayout {
    /// Ставит окошко низом на точку `at` окна `window`.
    pub fn new(painter: &Painter, guard: &CommitGuard, at: (f32, i32), window: PixelRect) -> Self {
        let scale = painter.style.scale;
        let margin = painter.scaled(MARGIN);
        let line_count = 1 + guard.shifts.len() + usize::from(!guard.rest.is_empty());
        let body = line_count * scale.size(LINE)
            + line_count * scale.size(LINE_GAP)
            + scale.size(NOTE)
            + 2 * scale.size(PAD);
        let height = 2 * scale.size(HEAD) + body;
        let max_width = (window.width as f32 - 2.0 * margin).max(1.0);
        let gap = painter.scaled(BUTTON_GAP);
        let button_widths = |shows_key| {
            CommitGuardButton::ALL.map(|button| {
                let label = guard.labels[button as usize];
                let key = key(guard, button).filter(|_| shows_key);

                match button {
                    CommitGuardButton::Cancel => {
                        painter.width(Face::Strong, label) + painter.scaled(2.0 * QUIET_PAD)
                    }
                    _ => painter.solid_width(BUTTON, (None, label, key)),
                }
            })
        };
        let foot_width = |widths: [f32; 3]| {
            widths.iter().sum::<f32>() + 2.0 * gap + painter.scaled(PAD + BUTTON_PAD)
        };
        // Клавиша на кнопке пропадает там, где не помещается.
        let shows_key = foot_width(button_widths(true)) <= max_width;
        let widths = button_widths(shows_key);
        let width = (painter.scaled(WIDTH).max(foot_width(widths))).min(max_width);
        let rect = Rect {
            left: at.0.min(window.width as f32 - margin - width).max(0.0),
            top: (at.1 - height as i32).max(0),
            width,
            height,
        };
        let button_height = scale.size(BUTTON);
        let top = rect.top
            + (height - scale.size(HEAD)) as i32
            + (scale.size(HEAD) - button_height) as i32 / 2;
        let place = |left: f32, width: f32| Rect {
            left,
            top,
            width,
            height: button_height,
        };
        let [cancel_width, commit_width, unstage_width] = widths;
        let unstage_left = rect.right() - painter.scaled(BUTTON_PAD) - unstage_width;
        let cancel_left = rect.left + painter.scaled(PAD);

        CommitGuardLayout {
            rect,
            buttons: [
                place(cancel_left, cancel_width),
                place(unstage_left - gap - commit_width, commit_width),
                place(unstage_left, unstage_width),
            ],
            shows_key,
        }
    }

    pub fn under(&self, at: (f64, f64)) -> Option<CommitGuardButton> {
        let index = self.buttons.iter().position(|rect| rect.contains(at))?;

        Some(CommitGuardButton::ALL[index])
    }

    pub fn paint(
        &self,
        painter: &mut Painter,
        guard: &CommitGuard,
        hovered: Option<CommitGuardButton>,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let rect = self.rect;
        let border = scale.size(1.0);
        painter.float(rect, FloatingShape::Popup);
        painter.bordered_rect(
            (rect.left, rect.right()),
            (rect.top, rect.height),
            (painter.scaled(10.0), border as f32),
            (theme.warning, theme.raised),
        );
        let hair = painter.raised_hair();
        let inner_edges = (rect.left + border as f32, rect.right() - border as f32);
        let left = rect.left + painter.scaled(PAD);
        let head = scale.size(HEAD);
        painter.icon(
            Icon::Warning,
            Size::S16,
            (left, rect.top, head),
            theme.warning,
        );
        let title_at = (
            left + scale.icon(Size::S16) + painter.scaled(ICON_GAP),
            scale.centered(Face::Strong, rect.top, head),
        );
        painter.write(Face::Strong, guard.title, title_at, theme.text);
        let body_top = rect.top + head as i32;
        (painter.out).fill(inner_edges, body_top - border as i32, border, hair);
        self.paint_body(painter, guard, (left, body_top + scale.size(PAD) as i32));
        let foot_top = rect.top + (rect.height - head) as i32;
        painter.out.fill(inner_edges, foot_top, border, hair);
        for (button, rect) in CommitGuardButton::ALL.into_iter().zip(self.buttons) {
            let is_hovered = hovered == Some(button);
            let label = guard.labels[button as usize];
            let focus = guard.focus == button;
            let kind = match button {
                CommitGuardButton::Cancel => {
                    if focus {
                        painter.focus_ring(rect, painter.scaled(6.0), theme.raised);
                    }
                    let ghost = GhostButton {
                        rect,
                        radius: 6.0,
                        surface: theme.raised,
                        hovered: is_hovered,
                        is_on: false,
                        disabled: false,
                    };
                    painter.ghost(ghost, theme.text);
                    let at = (
                        rect.left + painter.scaled(QUIET_PAD),
                        scale.centered(Face::Strong, rect.top, rect.height),
                    );
                    painter.write(Face::Strong, label, at, theme.text);
                    continue;
                }
                CommitGuardButton::Commit => FilledButtonKind::Secondary,
                CommitGuardButton::Unstage => FilledButtonKind::Primary,
            };
            painter.solid(FilledButton {
                rect,
                kind,
                surface: theme.raised,
                hovered: is_hovered,
                disabled: false,
                focus,
                icon: None,
                label,
                key: key(guard, button).filter(|_| self.shows_key),
            });
        }
    }

    fn paint_body(&self, painter: &mut Painter, guard: &CommitGuard, (left, top): (f32, i32)) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let line = scale.size(LINE);
        let step = (line + scale.size(LINE_GAP)) as i32;
        let right = self.rect.right() - painter.scaled(PAD);
        let mut top = top;
        let at = (left, scale.centered(Face::Body, top, line));
        painter.write(Face::Body, guard.text, at, theme.text);
        top += step;
        let text_top = |top| scale.centered(Face::Mono, top, line);
        let pad = painter.scaled(NAME_PAD);
        for (path, shift) in guard.shifts {
            let shift = format!("({shift})");
            let room = right - left - 4.0 * pad - painter.width(Face::Mono, &shift);
            let name = painter.fonts.fit_start(Face::Mono, path, room, scale);
            let chip = (left, left + name.width() + 2.0 * pad);
            let fill = painter.raised_hover();
            painter.out.round(chip, (top, line), pad, fill);
            painter
                .out
                .text(&name, (left + pad, text_top(top)), theme.text);
            painter.write(
                Face::Mono,
                &shift,
                (chip.1 + 2.0 * pad, text_top(top)),
                theme.text,
            );
            top += step;
        }
        if !guard.rest.is_empty() {
            let at = (left, scale.centered(Face::Body, top, line));
            painter.write(Face::Body, guard.rest, at, theme.muted);
            top += step;
        }
        let (note, commit) = guard.note;
        let note_row = scale.size(NOTE);
        let note = painter.fonts.fit(Face::Caption, note, right - left, scale);
        let note_top = scale.centered(Face::Caption, top, note_row);
        painter.out.text(&note, (left, note_top), theme.muted);
        let commit_top = scale.centered(Face::Mono, top, note_row);
        let commit_left = left + note.width() + painter.width(Face::Caption, " ");
        painter.write(Face::Mono, commit, (commit_left, commit_top), theme.muted);
    }
}

/// Клавиша на кнопке: Enter показан на основной, когда она выбрана.
fn key(guard: &CommitGuard, button: CommitGuardButton) -> Option<KeyAction> {
    let is_shown = button == CommitGuardButton::Unstage && guard.focus == button;

    is_shown.then_some(KeyAction::ListAccept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    #[test]
    fn buttons_stand_apart_inside_the_window() {
        let fonts = Fonts::new();
        let shifts = vec![("frontend/.storybook".repeat(5), "3f9a1c2 → 8e04b7d".into()); 3];
        let guard = CommitGuard {
            title: "Сдвиг подмодуля в индексе",
            text: "В коммит попадёт сдвиг подмодулей",
            shifts: &shifts,
            rest: "и ещё 2",
            note: ("пояснение", "8e04b7d"),
            labels: ["Отмена", "Коммит со сдвигом", "Убрать подмодули из индекса"],
            focus: CommitGuardButton::Unstage,
        };
        for width in [500, 1200] {
            let mut out = DrawList::default();
            let painter = &mut Painter {
                out: &mut out,
                style: &DEFAULT_STYLE,
                fonts: &fonts,
            };
            let window = PixelRect {
                left: 0,
                top: 0,
                width,
                height: 700,
            };
            let layout = CommitGuardLayout::new(painter, &guard, (12.0, 550), window);
            assert_eq!(layout.rect.top + layout.rect.height as i32, 550);
            assert!(layout.rect.right() <= width as f32);
            let [cancel, commit, unstage] = layout.buttons;
            assert!(cancel.right() <= commit.left && commit.right() < unstage.left);
            let center = |rect: Rect| {
                let left = f64::from(rect.left + rect.width / 2.0);

                (left, f64::from(rect.top + 3))
            };
            assert_eq!(
                layout.under(center(unstage)),
                Some(CommitGuardButton::Unstage)
            );
            assert_eq!(
                layout.under(center(cancel)),
                Some(CommitGuardButton::Cancel)
            );
            assert_eq!(layout.under((20.0, f64::from(layout.rect.top + 2))), None);
            layout.paint(painter, &guard, None);
            let right = layout.rect.right();
            for text in out.texts() {
                assert!(text.left + text.width <= right, "{}", text.text);
            }
        }
    }
}
