//! Шапка сравнения: путь файла, сколько строк добавлено и удалено, номер изменения со стрелками и
//! переключатель вида.

use super::{DiffSpot, FilledButton, FilledButtonKind, GhostButton, HistorySpot, Painter};
use crate::{
    draw::{Face, Fit, HAIRLINE_ALPHA, Icon, Rect, UiStyle},
    keys::KeyAction,
};
use pepe_core::ShownName;

/// Размеры при масштабе 1: высота, поля слева и справа, промежуток, кнопки.
const HEIGHT: f32 = 36.0;
const PAD_LEFT: f32 = 16.0;
const PAD_RIGHT: f32 = 8.0;
const GAP: f32 = 8.0;
const BUTTON: f32 = 24.0;

pub struct DiffHeader<'a> {
    /// Директория от корня репозитория вместе с чертой после неё и имя файла.
    pub dir: ShownName<'a>,
    pub name: ShownName<'a>,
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

        // В узкой шапке кнопки, которым не хватило места, пропадают с левой.
        buttons.retain(|(_, rect)| rect.left >= 0.0);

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
        self.paint_file(painter, header);
        if !header.position.is_empty() {
            if self.position_left >= 0.0 {
                let right = self.position_left + painter.width(Face::Small, header.position);
                let row = ((self.position_left, right), 0, height);
                painter.write_row(
                    (Face::Small, header.position),
                    row,
                    Fit::CutEnd,
                    theme.muted,
                );
            }
            if self.key_left >= 0.0 {
                painter.kbd(KeyAction::CodeNextChange, (self.key_left, 0, height), None);
            }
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

    /// Рисует слева от `text_right` путь файла, счётчики строк и пояснение. В узком заголовке
    /// укорачивается каталог, за ним имя, а счётчик, которому нет места, пропадает.
    fn paint_file(&self, painter: &mut Painter, header: &DiffHeader) {
        let theme = painter.style.theme;
        let mut left = painter.scaled(PAD_LEFT);
        let right = self.text_right;
        let row_of = |edges| (edges, 0, self.height);
        let room = |left: f32| (right - left).max(0.0);
        let name = (Face::Mono, &header.name);
        let name_width = painter.width(name.0, &name.1.text).min(room(left));
        let dir = (Face::Mono, &header.dir);
        let dir_row = row_of((left, right - name_width));
        left += painter.write_name(dir, dir_row, Fit::CutStart, theme.dim);
        left += painter.write_name(name, row_of((left, right)), Fit::CutEnd, theme.text);
        left += painter.scaled(GAP);
        let (added, deleted) = header.lines;
        for (sign, count, color) in [('+', added, theme.added), ('-', deleted, theme.deleted)] {
            let label = format!("{sign}{count}");
            if count > 0 && painter.width(Face::Small, &label) <= room(left) {
                let row = row_of((left, right));
                left += painter.write_row((Face::Small, &label), row, Fit::CutEnd, color);
                left += painter.scaled(GAP / 2.0);
            }
        }
        let note = (Face::Caption, header.note);
        painter.write_row(note, row_of((left, right)), Fit::CutEnd, theme.muted);
    }
}
