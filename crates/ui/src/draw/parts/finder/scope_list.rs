//! Список под полем строки параметров: директории, недавние маски, дерево директорий проекта.

use super::super::{Painter, RowBackground, RowState, Surface, list::ROW_ICON_ROOM};
use crate::{
    draw::{Face, FloatingShape, Icon, PixelRect, Rect, Size, UiStyle},
    keys::KeyAction,
    text::{UiText, t},
};

/// Строка списка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScopeRow<'a> {
    Title(&'a str),
    Separator,
    /// Надпись вместо пустого списка.
    Note(&'a str),
    /// Директория: путь, сколько его первых символов набрано и подпись справа.
    Directory {
        path: &'a str,
        typed_length: usize,
        aside: &'a str,
    },
    /// Маска, подпись справа и нынешняя ли она.
    Mask {
        text: &'a str,
        aside: &'a str,
        is_current: bool,
    },
    /// Строка дерева: имя, уровень и раскрыта ли; `None` - поддиректорий в ней нет.
    Node {
        name: &'a str,
        depth: usize,
        is_open: Option<bool>,
    },
}

impl ScopeRow<'_> {
    /// Можно ли выбрать строку.
    pub fn is_choice(&self) -> bool {
        !matches!(
            self,
            ScopeRow::Title(_) | ScopeRow::Separator | ScopeRow::Note(_)
        )
    }

    fn height(&self, style: &UiStyle) -> usize {
        match self {
            ScopeRow::Separator => style.scale.size(1.0) + 2 * style.scale.size(SEPARATOR_MARGIN),
            _ => style.scale.size(ROW),
        }
    }
}

/// Верх и низ каждой строки от верха списка.
pub fn scope_row_edges(style: &UiStyle, rows: &[ScopeRow]) -> Vec<(f64, f64)> {
    let mut bottom = 0.0;

    (rows.iter())
        .map(|row| {
            let top = bottom;
            bottom += row.height(style) as f64;

            (top, bottom)
        })
        .collect()
}

/// Подсказка под списком.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScopeListFooter {
    /// Клавиши поля директории.
    Directory,
    /// Клавиши дерева директорий.
    Tree,
    /// Как пишут маски.
    Mask,
}

impl ScopeListFooter {
    fn keys(self) -> &'static [(KeyAction, UiText)] {
        match self {
            ScopeListFooter::Directory => &[
                (KeyAction::FocusNext, UiText::CompletePath),
                (KeyAction::ListDown, UiText::WalkTheList),
                (KeyAction::ListAccept, UiText::ChooseIt),
            ],
            ScopeListFooter::Tree => &[
                (KeyAction::CaretRight, UiText::ExpandIt),
                (KeyAction::ListDown, UiText::WalkTheList),
                (KeyAction::ListAccept, UiText::ChooseIt),
            ],
            ScopeListFooter::Mask => &[],
        }
    }

    fn height(self, style: &UiStyle) -> usize {
        let scale = style.scale;
        let lines = match self {
            ScopeListFooter::Mask => 2 * scale.size(NOTE_LINE) + scale.size(NOTE_GAP),
            _ => scale.size(KEY_LINE),
        };

        lines + scale.size(FOOTER_TOP) + scale.size(FOOTER_BOTTOM)
    }
}

pub struct ScopeListView<'a> {
    pub rows: &'a [ScopeRow<'a>],
    /// Строка, выбранная клавишами.
    pub selected: Option<usize>,
    pub footer: ScopeListFooter,
    /// Прокрутка в пикселях.
    pub top: f64,
}

/// Раскладка списка; места отсчитываются от угла области редактора.
pub struct ScopeListLayout {
    pub rect: Rect,
    /// Верх полосы строк и её высота.
    list_top: i32,
    pub list_height: usize,
    /// Высота всех строк.
    pub content_height: f64,
    /// `None` - в низкой области места подвалу нет.
    footer: Option<Rect>,
}

impl ScopeListLayout {
    /// Ставит список под поле `field` области `area`.
    pub fn new(
        style: &UiStyle,
        field: Rect,
        (rows, footer): (&[ScopeRow], ScopeListFooter),
        area: PixelRect,
    ) -> Self {
        let scale = style.scale;
        let content_height = scope_row_edges(style, rows)
            .last()
            .map_or(0.0, |edges| edges.1);
        let padding = scale.size(PAD);
        let top = field.top + field.height as i32 + scale.size(FIELD_GAP) as i32;
        let room = (area.height as i32 - top).max(0) as usize;
        let has_footer = 3 * padding + footer.height(style) <= room;
        let footer_height = if has_footer { footer.height(style) } else { 0 };
        let fixed_height = 2 * padding + footer_height + padding;
        let max_height = scale
            .size(MAX_ROWS * ROW)
            .min(room.saturating_sub(fixed_height));
        let list_height = (content_height as usize).min(max_height);
        let width = (WIDTH * scale.ui).min(area.width as f32);
        let rect = Rect {
            left: field.left.min(area.width as f32 - width).max(0.0),
            top,
            width,
            height: 2 * padding + list_height + footer_height,
        };

        ScopeListLayout {
            rect,
            list_top: top + padding as i32,
            list_height,
            content_height,
            footer: has_footer.then_some(Rect {
                top: top + (padding + list_height) as i32,
                height: footer_height,
                ..rect
            }),
        }
    }

    /// Видимые строки: номер, строка и её место.
    fn visible_rows<'a>(
        &self,
        style: &UiStyle,
        view: &ScopeListView<'a>,
    ) -> Vec<(usize, ScopeRow<'a>, Rect)> {
        let padding = PAD * style.scale.ui;
        let edges = scope_row_edges(style, view.rows);
        let bottom = view.top + self.list_height as f64;
        let rows = view.rows.iter().zip(edges).enumerate();

        rows.filter(|(_, (_, (row_top, row_bottom)))| *row_bottom > view.top && *row_top < bottom)
            .map(|(index, (row, (row_top, row_bottom)))| {
                let rect = Rect {
                    left: self.rect.left + padding,
                    top: self.list_top + (row_top - view.top).round() as i32,
                    width: self.rect.width - 2.0 * padding,
                    height: (row_bottom - row_top) as usize,
                };

                (index, *row, rect)
            })
            .collect()
    }

    /// Строка под точкой, её место и попала ли точка в стрелку дерева.
    pub fn under(
        &self,
        painter: &Painter,
        view: &ScopeListView,
        at: (f64, f64),
    ) -> Option<(usize, Rect, bool)> {
        let list = Rect {
            top: self.list_top,
            height: self.list_height,
            ..self.rect
        };
        let rows = self.visible_rows(painter.style, view).into_iter();
        let (index, row, rect) = rows
            .filter(|(_, row, _)| row.is_choice() && list.contains(at))
            .find(|(.., rect)| rect.contains(at))?;
        let is_arrow = match row {
            ScopeRow::Node {
                depth,
                is_open: Some(_),
                ..
            } => arrow_rect(painter, rect, depth).contains(at),
            _ => false,
        };

        Some((index, rect, is_arrow))
    }

    /// Рисует список; `hovered` - строка под указателем.
    pub fn paint(&self, painter: &mut Painter, view: &ScopeListView, hovered: Option<usize>) {
        painter.float(self.rect, FloatingShape::Popup);
        let list_rect = PixelRect {
            left: 0,
            top: self.list_top.max(0) as usize,
            width: self.rect.right().ceil().max(0.0) as usize,
            height: self.list_height,
        };
        painter.viewport(list_rect, |painter| {
            for (index, row, rect) in self.visible_rows(painter.style, view) {
                let rect = Rect {
                    top: rect.top - self.list_top,
                    ..rect
                };
                let marks = (view.selected == Some(index), hovered == Some(index));
                paint_row(painter, row, rect, marks);
            }
        });
        match (self.footer, view.footer) {
            (None, _) => {}
            (Some(rect), ScopeListFooter::Mask) => paint_mask_notes(painter, rect),
            (Some(rect), footer) => paint_keys(painter, rect, footer),
        }
    }
}

/// Рисует в подвале `rect` клавиши списка; те, которым нет места, пропадают с конца.
fn paint_keys(painter: &mut Painter, rect: Rect, footer: ScopeListFooter) {
    let (dim, scale) = (painter.style.theme.dim, painter.style.scale);
    let (top, height) = (
        rect.top + scale.size(FOOTER_TOP) as i32,
        scale.size(KEY_LINE),
    );
    let mut left = rect.left + painter.scaled(PAD + ROW_PAD);
    for &(key, label) in footer.keys() {
        let width =
            painter.kbd_width(key) + painter.scaled(4.0) + painter.width(Face::Caption, t(label));
        if left + width > rect.right() - painter.scaled(PAD) {
            break;
        }
        left += painter.kbd(key, (left, top, height), None) + painter.scaled(4.0);
        let text_top = scale.centered(Face::Caption, top, height);
        left += painter.write(Face::Caption, t(label), (left, text_top), dim)
            + painter.scaled(KEYS_GAP);
    }
}

/// Рисует в подвале `rect` образцы масок.
fn paint_mask_notes(painter: &mut Painter, rect: Rect) {
    let (dim, scale) = (painter.style.theme.dim, painter.style.scale);
    let mut top = rect.top + scale.size(FOOTER_TOP) as i32;
    let line_height = scale.size(NOTE_LINE);
    for (label, example) in [
        (UiText::SeveralMasks, "*.php, *.twig"),
        (UiText::ExcludedMask, "!*Test.php"),
    ] {
        let mut left = rect.left + painter.scaled(PAD + ROW_PAD);
        let label_top = scale.centered(Face::Caption, top, line_height);
        left +=
            painter.write(Face::Caption, t(label), (left, label_top), dim) + painter.scaled(4.0);
        let example_top = scale.centered(Face::Mono, top, line_height);
        painter.write(Face::Mono, example, (left, example_top), dim);
        top += (line_height + scale.size(NOTE_GAP)) as i32;
    }
}

/// Место стрелки в строке дерева `row` уровня `depth`.
fn arrow_rect(painter: &Painter, row: Rect, depth: usize) -> Rect {
    Rect {
        left: row.left + painter.scaled(depth as f32 * INDENT),
        width: painter.scaled(ROW_PAD + ARROW),
        ..row
    }
}

fn paint_row(
    painter: &mut Painter,
    row: ScopeRow,
    rect: Rect,
    (is_selected, is_hovered): (bool, bool),
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let Rect { top, height, .. } = rect;
    let (left, right) = (
        rect.left + painter.scaled(ROW_PAD),
        rect.right() - painter.scaled(ROW_PAD),
    );
    let faint = match row.is_choice() {
        false => theme.dim,
        true => {
            let mark = if is_selected {
                RowState::Selected
            } else {
                RowState::Plain
            };
            let background = RowBackground {
                rect,
                mark,
                hovered: is_hovered,
                surface: Surface::Raised,
            };

            painter.row(background).faint
        }
    };
    match row {
        ScopeRow::Separator => {
            let margin = scale.size(SEPARATOR_MARGIN) as i32;
            let border_color = painter.raised_hair();
            (painter.out).fill((left, right), top + margin, scale.size(1.0), border_color);
        }
        ScopeRow::Title(title) => {
            // Поле над заголовком - 6, под ним - 2.
            let line_top = top + scale.size(TITLE_TOP) as i32;
            let text_top = scale.centered(Face::Label, line_top, scale.size(NOTE_LINE));
            painter.write(Face::Label, title, (left, text_top), theme.muted);
        }
        ScopeRow::Note(note) => {
            let text_top = scale.centered(Face::Caption, top, height);
            painter.write(Face::Caption, note, (left, text_top), theme.dim);
        }
        ScopeRow::Directory {
            path,
            typed_length,
            aside,
        } => {
            let text_left = painter.row_icon(Icon::Folder, (left, top, height), faint);
            let aside_left = painter.row_aside((Face::Small, aside), (right, top, height), faint);
            let max_width = aside_left - painter.scaled(ROW_PAD) - text_left;
            let text = painter.fonts.fit_start(Face::Mono, path, max_width, scale);
            let at = (text_left, scale.centered(Face::Mono, top, height));
            painter.out.text(&text, at, theme.text);
            let letters: Vec<usize> = (0..typed_length).collect();
            painter.underline(Face::Mono, (text.text(), path, &letters), at);
        }
        ScopeRow::Mask {
            text,
            aside,
            is_current,
        } => {
            if is_current {
                painter.icon(Icon::Check, Size::S16, (left, top, height), theme.text);
            }
            let text_left = left + painter.scaled(ROW_ICON_ROOM);
            let aside_left = painter.row_aside((Face::Small, aside), (right, top, height), faint);
            let max_width = aside_left - text_left;
            let text = painter.fonts.fit(Face::Mono, text, max_width, scale);
            let at = (text_left, scale.centered(Face::Mono, top, height));
            painter.out.text(&text, at, theme.text);
        }
        ScopeRow::Node {
            name,
            depth,
            is_open,
        } => {
            let left = left + painter.scaled(depth as f32 * INDENT);
            if let Some(is_open) = is_open {
                let arrow = if is_open {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                };
                painter.icon(arrow, Size::S16, (left, top, height), faint);
            }
            let icon = if is_open == Some(true) {
                Icon::FolderOpen
            } else {
                Icon::Folder
            };
            let icon_left = left + painter.scaled(ARROW);
            let text_left = painter.row_icon(icon, (icon_left, top, height), faint);
            let text = painter
                .fonts
                .fit(Face::Body, name, right - text_left, scale);
            let at = (text_left, scale.centered(Face::Body, top, height));
            painter.out.text(&text, at, theme.text);
        }
    }
}

/// Размеры при масштабе 1 (`pc-menu`, `ps-drop`): ширина, поле вокруг строк, промежуток до поля
/// ввода, строка, наибольшее число строк без прокрутки, поле внутри строки, отступы черты, поле над
/// заголовком группы.
const WIDTH: f32 = 320.0;
const PAD: f32 = 4.0;
const FIELD_GAP: f32 = 4.0;
const ROW: f32 = 24.0;
const MAX_ROWS: f32 = 14.0;
const ROW_PAD: f32 = 8.0;
const SEPARATOR_MARGIN: f32 = 4.0;
const TITLE_TOP: f32 = 6.0;
/// Дерево: отступ уровня и место стрелки.
const INDENT: f32 = 16.0;
const ARROW: f32 = 20.0;
/// Подсказка под списком (`ps-drop-foot`): поля над и под ней, строка клавиш, строка пояснения и
/// промежуток между ними, промежуток между клавишами.
const FOOTER_TOP: f32 = 6.0;
const FOOTER_BOTTOM: f32 = 4.0;
const KEY_LINE: f32 = 18.0;
const NOTE_LINE: f32 = 16.0;
const NOTE_GAP: f32 = 2.0;
const KEYS_GAP: f32 = 12.0;
