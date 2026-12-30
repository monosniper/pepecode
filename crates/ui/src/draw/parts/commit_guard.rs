//! Окошко над полем коммита: в индексе лежит сдвиг подмодуля. Называет подмодули, их записанный и
//! текущий коммиты и предлагает убрать их из индекса.

use super::{
    FilledButton, FilledButtonKind, Painter,
    button::{PlainButton, narrowed},
    window_body::WindowBody,
};
use crate::{
    draw::{Face, Fit, FloatingShape, Icon, PixelRect, Rect, Row, Size},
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
    /// На сколько пикселей прокручено тело.
    pub scroll_top: f32,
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
    pub body: WindowBody,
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
        let content_height = line_count * scale.size(LINE)
            + line_count * scale.size(LINE_GAP)
            + scale.size(NOTE)
            + 2 * scale.size(PAD);
        let top = scale.size(MARGIN).min(at.1.max(0) as usize);
        let max_body = (at.1.max(0) as usize).saturating_sub(top + 2 * scale.size(HEAD));
        let body = WindowBody::new(
            content_height,
            max_body.max(scale.size(LINE)),
            guard.scroll_top,
        );
        let height = 2 * scale.size(HEAD) + body.page() as usize;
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
        let button_room = max_width - (foot_width(widths) - widths.iter().sum::<f32>());
        let narrowed_widths = narrowed(widths.to_vec(), button_room);
        let widths = [0, 1, 2].map(|button| narrowed_widths[button]);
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
            body: body.placed(rect, rect.top + scale.size(HEAD) as i32),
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
        let title_edges = (
            left + scale.icon(Size::S16) + painter.scaled(ICON_GAP),
            rect.right() - painter.scaled(PAD),
        );
        let row = (title_edges, rect.top, head);
        painter.write_row((Face::Strong, guard.title), row, Fit::CutEnd, theme.text);
        let body_top = rect.top + head as i32;
        (painter.out).fill(inner_edges, body_top - border as i32, border, hair);
        self.body.paint(painter, |painter, corner| {
            self.paint_body(painter, guard, corner)
        });
        let foot_top = rect.top + (rect.height - head) as i32;
        painter.out.fill(inner_edges, foot_top, border, hair);
        for (button, rect) in CommitGuardButton::ALL.into_iter().zip(self.buttons) {
            let is_hovered = hovered == Some(button);
            let label = guard.labels[button as usize];
            let focus = guard.focus == button;
            let kind = match button {
                CommitGuardButton::Cancel => {
                    painter.plain_button(PlainButton {
                        rect,
                        label,
                        padding: QUIET_PAD,
                        color: theme.text,
                        surface: theme.raised,
                        hovered: is_hovered,
                        focus,
                    });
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

    /// Рисует тело с левым верхним углом `corner`.
    fn paint_body(&self, painter: &mut Painter, guard: &CommitGuard, corner: (f32, i32)) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let line = scale.size(LINE);
        let step = (line + scale.size(LINE_GAP)) as i32;
        let left = corner.0 + painter.scaled(PAD);
        let right = corner.0 + self.rect.width - painter.scaled(PAD);
        let first_top = scale.size(PAD) as i32;
        let texts = std::iter::once((guard.text, theme.text));
        let rest = (!guard.rest.is_empty()).then_some((guard.rest, theme.muted));
        let rest_index = 1 + guard.shifts.len();
        let texts = texts.enumerate().chain(rest.map(|rest| (rest_index, rest)));
        for (index, (text, color)) in texts {
            let top = first_top + index as i32 * step;
            if self.body.is_shown((top, line)) {
                let row = ((left, right), corner.1 + top, line);
                painter.write_row((Face::Body, text), row, Fit::CutEnd, color);
            }
        }
        for (index, (path, shift)) in guard.shifts.iter().enumerate() {
            let top = first_top + (1 + index) as i32 * step;
            if self.body.is_shown((top, line)) {
                let row = ((left, right), corner.1 + top, line);
                paint_shift(painter, (path, shift), row);
            }
        }
        let (note, commit) = guard.note;
        let note_row = scale.size(NOTE);
        let line_count = rest_index + usize::from(rest.is_some());
        let top = first_top + line_count as i32 * step;
        if self.body.is_shown((top, note_row)) {
            let commit_width = painter.width(Face::Mono, commit);
            let gap = painter.width(Face::Caption, " ");
            let row = |edges| (edges, corner.1 + top, note_row);
            let note_row = row((left, right - commit_width - gap));
            let note_width =
                painter.write_row((Face::Caption, note), note_row, Fit::CutEnd, theme.muted);
            let commit_row = row((left + note_width + gap, right));
            painter.write_row((Face::Mono, commit), commit_row, Fit::CutEnd, theme.muted);
        }
    }
}

/// Рисует подмодуль: путь на фоне и его сдвиг.
fn paint_shift(painter: &mut Painter, (path, shift): (&str, &str), row: Row) {
    let theme = painter.style.theme;
    let ((left, right), top, height) = row;
    let shift = format!("({shift})");
    let pad = painter.scaled(NAME_PAD);
    let shift_width = painter.width(Face::Mono, &shift);
    let max_right = (right - shift_width - 3.0 * pad).max(left + pad);
    let path_width = (painter.width(Face::Mono, path)).min(max_right - left - pad);
    let path_right = left + pad + path_width;
    let fill = painter.raised_hover();
    let chip = (left, path_right + pad);
    painter.out.round(chip, (top, height), pad, fill);
    let path_row = ((left + pad, path_right), top, height);
    painter.write_row((Face::Mono, path), path_row, Fit::CutStart, theme.text);
    let shift_row = ((chip.1 + 2.0 * pad, right), top, height);
    painter.write_row((Face::Mono, &shift), shift_row, Fit::CutEnd, theme.text);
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
            scroll_top: 0.0,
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
