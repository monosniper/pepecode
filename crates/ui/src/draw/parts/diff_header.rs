//! Шапка сравнения: путь файла, сколько строк добавлено и удалено, номер изменения со стрелками и
//! переключатель вида.

use super::{DiffSpot, FilledButton, FilledButtonKind, GhostButton, HistorySpot, Painter};
use crate::{
    draw::{Face, HAIRLINE_ALPHA, Icon, PixelRect, Rect, UiStyle},
    keys::KeyAction,
};

/// Размеры при масштабе 1: высота, поля слева и справа, промежуток, кнопки.
const HEIGHT: f32 = 36.0;
const PAD_LEFT: f32 = 16.0;
const PAD_RIGHT: f32 = 8.0;
const GAP: f32 = 8.0;
const BUTTON: f32 = 24.0;

pub struct DiffHeader<'a> {
    /// Директория от корня репозитория вместе с чертой после неё и имя файла.
    pub dir: &'a str,
    pub name: &'a str,
    /// Сколько строк добавлено и удалено.
    pub lines: (usize, usize),
    /// "1 / 2"; пустая - изменений нет.
    pub position: &'a str,
    /// `None` - вид не переключают.
    pub is_split: Option<bool>,
    /// Сообщение коммита после имени.
    pub note: &'a str,
    /// Надпись кнопки, которая открывает коммит.
    pub button: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffHeaderSpot {
    Previous,
    Next,
    Unified,
    Split,
    OpenCommit,
}

/// Место вкладки сравнения.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffTabSpot {
    Header(DiffHeaderSpot),
    Body(DiffSpot),
    /// Автор строки сравнения с этим номером в колонке авторов.
    Author(usize),
    Scrollbar,
    /// Список коммитов вкладки "История".
    History(HistorySpot),
}

/// Раскладка шапки в области; места отсчитываются от её угла.
pub struct DiffHeaderLayout {
    pub height: usize,
    /// Правый край, до которого доходит путь.
    text_right: f32,
    position_left: f32,
    key_left: f32,
    buttons: Vec<(DiffHeaderSpot, Rect)>,
}

impl DiffHeaderLayout {
    /// Высота любой шапки.
    pub fn height_of(style: &UiStyle) -> usize {
        style.scale.size(HEIGHT)
    }

    pub fn new(painter: &Painter, header: &DiffHeader, width: f32) -> Self {
        let height = Self::height_of(painter.style);
        let side = painter.style.scale.size(BUTTON);
        let top = ((height - side) / 2) as i32;
        let mut right = width - painter.scaled(PAD_RIGHT);
        let mut buttons = Vec::new();
        if let Some(label) = header.button {
            let width = painter.solid_width(BUTTON, (Some(Icon::External), label, None));
            right -= width;
            let rect = Rect {
                left: right,
                top,
                width,
                height: side,
            };
            buttons.push((DiffHeaderSpot::OpenCommit, rect));
            right -= painter.scaled(GAP);
        }
        let mut push = |spot, right: &mut f32| {
            *right -= painter.scaled(BUTTON);
            let rect = Rect {
                left: *right,
                top,
                width: painter.scaled(BUTTON),
                height: side,
            };
            buttons.push((spot, rect));
        };
        if header.is_split.is_some() {
            push(DiffHeaderSpot::Split, &mut right);
            push(DiffHeaderSpot::Unified, &mut right);
            right -= painter.scaled(GAP);
        }
        let mut key_left = right;
        let mut position_left = right;
        if !header.position.is_empty() {
            key_left = right - painter.kbd_width(KeyAction::CodeNextChange);
            right = key_left - painter.scaled(GAP);
            push(DiffHeaderSpot::Next, &mut right);
            right -= painter.scaled(GAP);
            push(DiffHeaderSpot::Previous, &mut right);
            position_left =
                right - painter.scaled(GAP) - painter.width(Face::Small, header.position);
        }

        DiffHeaderLayout {
            height,
            text_right: position_left - painter.scaled(GAP),
            position_left,
            key_left,
            buttons,
        }
    }

    pub fn under(&self, at: (f64, f64)) -> Option<(DiffHeaderSpot, Rect)> {
        self.buttons
            .iter()
            .find(|(_, rect)| rect.contains(at))
            .copied()
    }

    pub fn paint(
        &self,
        painter: &mut Painter,
        header: &DiffHeader,
        (width, hovered): (f32, Option<DiffHeaderSpot>),
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let height = self.height;
        painter.out.fill((0.0, width), 0, height, theme.background);
        let border = scale.size(1.0);
        let hair = painter.style.on_text(HAIRLINE_ALPHA);
        (painter.out).fill((0.0, width), (height - border) as i32, border, hair);
        let clip = PixelRect {
            left: 0,
            top: 0,
            width: self.text_right.max(0.0) as usize,
            height,
        };
        painter.part(clip, |painter| {
            let mut left = painter.scaled(PAD_LEFT);
            let code_top = scale.centered(Face::Mono, 0, height);
            left += painter.write(Face::Mono, header.dir, (left, code_top), theme.dim);
            left += painter.write(Face::Mono, header.name, (left, code_top), theme.text);
            left += painter.scaled(GAP);
            let (added, deleted) = header.lines;
            let count_top = scale.centered(Face::Small, 0, height);
            for (sign, count, color) in [('+', added, theme.added), ('-', deleted, theme.deleted)] {
                if count > 0 {
                    let label = format!("{sign}{count}");
                    left += painter.write(Face::Small, &label, (left, count_top), color);
                    left += painter.scaled(GAP / 2.0);
                }
            }
            let room = self.text_right - left;
            let note = painter.fonts.fit(Face::Caption, header.note, room, scale);
            let at = (left, scale.centered(Face::Caption, 0, height));
            painter.out.text(&note, at, theme.muted);
        });
        if !header.position.is_empty() {
            let at = (self.position_left, scale.centered(Face::Small, 0, height));
            painter.write(Face::Small, header.position, at, theme.muted);
            painter.kbd(KeyAction::CodeNextChange, (self.key_left, 0, height), None);
        }
        for &(spot, rect) in &self.buttons {
            let (icon, is_on) = match spot {
                DiffHeaderSpot::OpenCommit => {
                    painter.solid(FilledButton {
                        rect,
                        kind: FilledButtonKind::Secondary,
                        surface: theme.background,
                        hovered: hovered == Some(spot),
                        disabled: false,
                        focus: false,
                        icon: Some(Icon::External),
                        label: header.button.unwrap_or_default(),
                        key: None,
                    });
                    continue;
                }
                DiffHeaderSpot::Previous => (Icon::ArrowUp, false),
                DiffHeaderSpot::Next => (Icon::ArrowDown, false),
                DiffHeaderSpot::Unified => (Icon::ViewUnified, header.is_split == Some(false)),
                DiffHeaderSpot::Split => (Icon::ViewSplit, header.is_split == Some(true)),
            };
            let ghost = GhostButton {
                rect,
                radius: 4.0,
                surface: theme.background,
                hovered: hovered == Some(spot),
                is_on,
                disabled: false,
            };
            painter.icon_button((icon, theme.muted), ghost);
        }
    }
}
