//! Заглушка файла Git LFS, содержимое которого не скачано: что лежит на диске, кнопки, ход
//! скачивания и сам указатель.

use crate::draw::{
    Align, FILL_ACTIVE, Face, Fit, Icon, Item, Label, Paragraph, Rect, Run, Size,
    canvas::blend,
    icons::BADGE,
    parts::{
        FilledButton, FilledButtonKind, Painter,
        button::{PlainButton, narrowed},
    },
};

/// Размеры при масштабе 1: промежуток между частями, ряд заголовка, наибольшая ширина пояснения и
/// его ряд, добавочные отступы, кнопки, полоса хода и рамка указателя.
const GAP: f32 = 12.0;
const TITLE_ROW: f32 = 22.0;
const DETAIL_WIDTH: f32 = 440.0;
const ROW: f32 = 16.0;
const BUTTONS_TOP: f32 = 4.0;
const POINTER_TOP: f32 = 24.0;
const BUTTON: f32 = 28.0;
const BUTTON_GAP: f32 = 6.0;
const QUIET_PAD: f32 = 12.0;
const PROGRESS: (f32, f32) = (320.0, 3.0);
const BOX_PAD: (f32, f32) = (16.0, 12.0);
const BOX_ROW: f32 = 20.0;
const BOX_RADIUS: f32 = 10.0;
/// Наименьшее поле по бокам.
const MARGIN: f32 = 24.0;
/// Наименьшая доля кольца на кнопке: без хода видно, что работа идёт.
const MIN_SWEEP: f32 = 0.1;

/// Что делает кнопка заглушки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfsButton {
    Download,
    Cancel,
    Install,
    ChooseProgram,
    CheckAgain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfsButtonLook {
    Primary,
    Secondary,
    /// Без подложки.
    Quiet,
    /// Работа идёт: кнопка не нажимается, на месте значка - кольцо хода.
    Busy,
}

pub struct LfsView<'a> {
    pub icon: Icon,
    pub title: &'a str,
    pub detail: &'a str,
    /// Ход скачивания в процентах; `None` - оно не идёт.
    pub percent: Option<usize>,
    pub buttons: &'a [(LfsButton, LfsButtonLook, &'a str)],
    /// Команда для терминала.
    pub command: &'a [Run<'a>],
    pub pointer_label: &'a str,
    pub pointer: &'a str,
}

/// Места частей заглушки от угла её области. В низкой области нет текста указателя, а если мало и
/// этого - команды.
pub struct LfsLayout {
    width: f32,
    top: i32,
    title_top: i32,
    detail: Label,
    progress_top: i32,
    buttons: Vec<Rect>,
    command: Option<Label>,
    /// Верх надписи над текстом указателя и рамка текста.
    pointer: Option<(i32, Rect)>,
}

fn button_icon(button: LfsButton) -> Option<Icon> {
    match button {
        LfsButton::Download | LfsButton::Install => Some(Icon::Download),
        LfsButton::Cancel | LfsButton::ChooseProgram | LfsButton::CheckAgain => None,
    }
}

impl LfsLayout {
    pub fn new(painter: &Painter, (width, height): (usize, usize), view: &LfsView) -> Self {
        let scale = painter.style.scale;
        let px = |size: f32| scale.size(size) as i32;
        let width = width as f32;
        let max_width = (width - painter.scaled(2.0 * MARGIN)).max(1.0);
        let detail_width = painter.scaled(DETAIL_WIDTH).min(max_width);
        let text = |runs: &[Run], (width, height): (f32, usize)| {
            let frame = Rect {
                left: 0.0,
                top: 0,
                width,
                height,
            };
            let paragraph = Paragraph::new(runs).with_row_height(scale.size(ROW));

            painter.fonts.paragraph(paragraph, frame, Fit::Wrap, scale)
        };
        // Пояснению в низком месте достаётся то, что осталось от заголовка и кнопок.
        let title_top = scale.size(BADGE) as i32 + px(GAP);
        let detail_top = title_top + px(TITLE_ROW) + px(GAP);
        let mut foot_height = px(GAP + BUTTONS_TOP) + px(BUTTON);
        if view.percent.is_some() {
            foot_height += px(PROGRESS.1) + px(GAP);
        }
        let detail_room = height as i32 - 2 * px(GAP) - detail_top - foot_height;
        let detail_size = (detail_width, detail_room.max(px(ROW)) as usize);
        let detail = text(&[(Face::Caption, view.detail)], detail_size);
        let command = text(view.command, (max_width, usize::MAX));
        let button_width = |(button, look, label): &(LfsButton, LfsButtonLook, &str)| match look {
            LfsButtonLook::Quiet => {
                painter.width(Face::Strong, label) + painter.scaled(2.0 * QUIET_PAD)
            }
            _ => painter.solid_width(BUTTON, (button_icon(*button), label, None)),
        };
        let button_widths: Vec<f32> = view.buttons.iter().map(button_width).collect();
        let button_gap = painter.scaled(BUTTON_GAP);
        let gaps = button_gap * button_widths.len().saturating_sub(1) as f32;
        let button_widths = narrowed(button_widths, width - gaps);
        let buttons_width = button_widths.iter().sum::<f32>() + gaps;
        let pointer_lines = view.pointer.lines();
        let line_width = |line: &str| painter.width(Face::Mono, line);
        let text_width = pointer_lines.clone().map(line_width).fold(0.0, f32::max);
        let pointer_width = (text_width + painter.scaled(2.0 * BOX_PAD.0)).min(max_width);
        let pointer_height = pointer_lines.count() as i32 * px(BOX_ROW) + 2 * px(BOX_PAD.1);

        // Части складываются сверху вниз от нуля, а потом целиком встают посередине.
        let mut next_top = detail_top + detail.height() as i32 + px(GAP + BUTTONS_TOP);
        let progress_top = next_top;
        if view.percent.is_some() {
            next_top += px(PROGRESS.1) + px(GAP);
        }
        let buttons_top = next_top;
        let command_top = buttons_top + px(BUTTON) + px(GAP);
        let label_top = command_top + command.height() as i32 + px(GAP + POINTER_TOP);
        let pointer_top = label_top + px(ROW) + px(GAP);
        let room = height as i32 - 2 * px(GAP);
        let has_pointer = pointer_top + pointer_height <= room;
        let command_bottom = command_top + command.height() as i32;
        let has_command = command_bottom <= room;
        let total_height = match (has_pointer, has_command) {
            (true, _) => pointer_top + pointer_height,
            (false, true) => command_bottom,
            (false, false) => buttons_top + px(BUTTON),
        };
        let shift = ((height as i32 - total_height) / 2).max(px(GAP));
        // Строки надписи стоят посередине её места, а само место - посередине области.
        let centered = |label: Label, label_width: f32, top: i32| {
            let left = ((width - label_width) / 2.0).max(0.0);
            let row_height = label.height();
            let frame = Rect {
                left,
                top: top + shift,
                width: label_width.min(width),
                height: row_height,
            };

            label.in_frame(frame).aligned(Align::Center)
        };
        let mut left = ((width - buttons_width) / 2.0).max(0.0);
        let buttons = button_widths.into_iter().map(|button_width| {
            let rect = Rect {
                left,
                top: buttons_top + shift,
                width: button_width,
                height: scale.size(BUTTON),
            };
            left += button_width + button_gap;

            rect
        });

        LfsLayout {
            width,
            top: shift,
            title_top: title_top + shift,
            detail: centered(detail, detail_width, detail_top),
            progress_top: progress_top + shift,
            buttons: buttons.collect(),
            command: has_command.then(|| centered(command, max_width, command_top)),
            pointer: has_pointer.then(|| {
                let rect = Rect {
                    left: ((width - pointer_width) / 2.0).round(),
                    top: pointer_top + shift,
                    width: pointer_width,
                    height: pointer_height as usize,
                };

                (label_top + shift, rect)
            }),
        }
    }

    /// Кнопка под точкой `at`; та, которая не нажимается, не считается.
    pub fn under(&self, view: &LfsView, at: (f64, f64)) -> Option<LfsButton> {
        let index = self.buttons.iter().position(|rect| rect.contains(at))?;
        let (button, look, _) = view.buttons.get(index)?;

        (*look != LfsButtonLook::Busy).then_some(*button)
    }

    pub fn paint(&self, painter: &mut Painter, view: &LfsView, hovered: Option<LfsButton>) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let badge_left = (self.width - scale.size(BADGE) as f32) / 2.0;
        painter.icon_badge((badge_left, self.top), (view.icon, theme.muted));
        let edges = (0.0, self.width);
        let title_row = (edges, self.title_top, scale.size(TITLE_ROW));
        painter.write_centered((Face::Title, view.title), title_row, theme.text);
        if let Some((label_top, _)) = self.pointer {
            let label_row = (edges, label_top, scale.size(ROW));
            painter.write_centered((Face::Label, view.pointer_label), label_row, theme.muted);
        }
        painter.out.text(&self.detail, theme.muted);
        if let Some(command) = &self.command {
            painter.out.text(command, theme.dim);
        }
        if let Some(percent) = view.percent {
            self.paint_progress(painter, percent);
        }
        for ((button, look, label), &rect) in view.buttons.iter().zip(&self.buttons) {
            let is_hovered = hovered == Some(*button);
            self.paint_button(
                painter,
                (*button, *look, label),
                rect,
                (is_hovered, view.percent),
            );
        }
        if let Some((_, rect)) = self.pointer {
            Self::paint_pointer(painter, view.pointer, rect);
        }
    }

    fn paint_progress(&self, painter: &mut Painter, percent: usize) {
        let theme = painter.style.theme;
        let (width, height) = (
            painter.scaled(PROGRESS.0).min(self.width),
            painter.style.scale.size(PROGRESS.1),
        );
        let left = (self.width - width) / 2.0;
        let track = blend(theme.background, theme.text, FILL_ACTIVE);
        let radius = painter.scaled(2.0).min(height as f32 / 2.0);
        let rows = (self.progress_top, height);
        painter.out.round((left, left + width), rows, radius, track);
        let done_width = width * percent.min(100) as f32 / 100.0;
        if done_width > 0.0 {
            let edges = (left, left + done_width);
            painter.out.round(edges, rows, radius, theme.muted);
        }
    }

    fn paint_button(
        &self,
        painter: &mut Painter,
        (button, look, label): (LfsButton, LfsButtonLook, &str),
        rect: Rect,
        (hovered, percent): (bool, Option<usize>),
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let kind = match look {
            LfsButtonLook::Quiet => {
                return painter.plain_button(PlainButton {
                    rect,
                    label,
                    padding: QUIET_PAD,
                    color: theme.text,
                    surface: theme.background,
                    hovered,
                    focus: false,
                });
            }
            LfsButtonLook::Primary => FilledButtonKind::Primary,
            LfsButtonLook::Secondary | LfsButtonLook::Busy => FilledButtonKind::Secondary,
        };
        let is_busy = look == LfsButtonLook::Busy;
        painter.solid(FilledButton {
            rect,
            kind,
            surface: theme.background,
            hovered,
            disabled: is_busy,
            focus: false,
            icon: button_icon(button).filter(|_| !is_busy),
            label: if is_busy { "" } else { label },
            key: None,
        });
        if !is_busy {
            return;
        }
        let icon_side = scale.icon(Size::S16);
        let icon_left = rect.left + painter.scaled(QUIET_PAD);
        let sweep = percent.map_or(0.0, |percent| percent.min(100) as f32 / 100.0);
        painter.out.push(Item::Ring {
            center: (
                icon_left + icon_side / 2.0,
                rect.top as f32 + rect.height as f32 / 2.0,
            ),
            radius: painter.scaled(5.5),
            thick: painter.scaled(1.0),
            from: 0.0,
            sweep: sweep.max(MIN_SWEEP),
            color: theme.disabled,
        });
        let edges = (
            icon_left + icon_side + painter.scaled(BUTTON_GAP),
            rect.right() - painter.scaled(BUTTON_GAP),
        );
        let row = (edges, rect.top, rect.height);
        painter.write_row((Face::Strong, label), row, Fit::CutEnd, theme.disabled);
    }

    fn paint_pointer(painter: &mut Painter, pointer: &str, rect: Rect) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        painter.bordered_rect(
            (rect.left, rect.right()),
            (rect.top, rect.height),
            (painter.scaled(BOX_RADIUS), scale.size(1.0) as f32),
            (theme.hair, theme.inset),
        );
        let row = scale.size(BOX_ROW);
        let left = rect.left + painter.scaled(BOX_PAD.0);
        let right = rect.right() - painter.scaled(BOX_PAD.0);
        for (index, line) in pointer.lines().enumerate() {
            let top = rect.top + scale.size(BOX_PAD.1) as i32 + (index * row) as i32;
            let place = ((left, right), top, row);
            painter.write_row((Face::Mono, line), place, Fit::CutEnd, theme.muted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::{DEFAULT_STYLE, DrawList, Fonts};

    const POINTER: &str = "version https://git-lfs.github.com/spec/v1\noid sha256:4d\nsize 5";

    /// Места частей - как на доске: значок 334, кнопка 448, рамка указателя 568 в области,
    /// которая начинается со 110.
    #[test]
    fn parts_stand_in_the_middle_and_buttons_are_found() {
        let fonts = Fonts::new();
        let mut out = DrawList::default();
        let painter = &mut Painter {
            out: &mut out,
            style: &DEFAULT_STYLE,
            fonts: &fonts,
        };
        let command = [(Face::Mono, "git lfs pull --include a.png")];
        let view = |percent, buttons| LfsView {
            icon: Icon::Image,
            title: "Файл LFS не скачан",
            detail: "на диске указатель",
            percent,
            buttons,
            command: &command,
            pointer_label: "Указатель на диске",
            pointer: POINTER,
        };
        let buttons = [(LfsButton::Download, LfsButtonLook::Primary, "Скачать")];
        let missing = view(None, &buttons);
        let size = (1150, 766);
        let layout = LfsLayout::new(painter, size, &missing);
        assert_eq!(layout.top + 110, 334);
        assert_eq!(layout.buttons[0].top + 110, 448);
        assert_eq!(layout.pointer.unwrap().1.top + 110, 568);
        let center = |rect: Rect| (f64::from(rect.left) + 9.0, f64::from(rect.top) + 9.0);
        let at = center(layout.buttons[0]);
        assert_eq!(layout.under(&missing, at), Some(LfsButton::Download));
        assert_eq!(layout.under(&missing, (3.0, 3.0)), None);

        let buttons = [
            (LfsButton::Download, LfsButtonLook::Busy, "Скачивание…"),
            (LfsButton::Cancel, LfsButtonLook::Quiet, "Отменить"),
        ];
        let pulling = view(Some(36), &buttons);
        let layout = LfsLayout::new(painter, size, &pulling);
        let [busy, cancel] = layout.buttons[..] else {
            panic!("кнопок не две");
        };
        assert_eq!(layout.under(&pulling, center(busy)), None);
        assert_eq!(
            layout.under(&pulling, center(cancel)),
            Some(LfsButton::Cancel)
        );
        assert!(busy.right() < cancel.left);
        layout.paint(painter, &pulling, None);
        let texts = out.texts();
        for text in POINTER
            .lines()
            .chain(["Скачивание…", "Отменить", command[0].1])
        {
            assert!(texts.iter().any(|it| it.text == text), "{text}");
        }
    }
}
