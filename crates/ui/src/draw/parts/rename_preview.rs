//! Окно предпросмотра переименования: слева группы, файлы и места с отметками, справа выбранное
//! место - как было и как станет, внизу действия. Размеры - по доске "Переименование: предпросмотр".

use super::{
    CHECK, DiffView, FilledButton, FilledButtonKind, GhostButton, Painter, RowBackground, RowState,
    Surface,
};
use crate::{
    draw::{Face, FloatingShape, Icon, Item, PixelRect, Rect, Size, UiStyle},
    keys::KeyAction,
    syntax::Span,
};

const WIDTH: f32 = 1120.0;
const HEIGHT: f32 = 672.0;
const MARGIN: f32 = 24.0;
const PAD: f32 = 24.0;
const PAD_TOP: f32 = 20.0;
const PAD_BOTTOM: f32 = 16.0;
const HEAD: f32 = 24.0;
const NAMES: f32 = 20.0;
const NAMES_GAP: f32 = 8.0;
const BODY_GAP: f32 = 12.0;
const FOOT_GAP: f32 = 20.0;
const BUTTON: f32 = 32.0;
const BUTTON_GAP: f32 = 8.0;
const COLUMN_GAP: f32 = 12.0;
/// Доля ширины у дерева мест; справа от него - выбранное место.
const TREE_SHARE: f32 = 0.391;
const LIST_PAD: f32 = 4.0;
const GROUP: f32 = 28.0;
const ROW: f32 = 25.0;
const ROW_FILL: f32 = 24.0;
const ROW_PAD: f32 = 8.0;
const GAP: f32 = 8.0;
const CHEVRON: f32 = 20.0;
const PLACE_INDENT: f32 = 36.0;
const LINE_NUMBER: f32 = 36.0;
const PLACE_HEAD: f32 = 34.0;
const DIFF_PAD: f32 = 8.0;
const RADIUS: f32 = 8.0;

/// Отметка группы, файла или места; `Mixed` - отмечена часть мест.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Off,
    Mixed,
    On,
}

#[derive(Clone, Debug)]
pub enum RenameRow<'a> {
    Group {
        title: &'a str,
        counts: String,
        check: CheckState,
    },
    File {
        name: &'a str,
        dir: &'a str,
        count: usize,
        is_open: bool,
        check: CheckState,
    },
    Place {
        /// Номер строки с единицы.
        line: usize,
        /// Строка файла без отступа, её цвета и где в ней имя.
        code: (&'a str, &'a [Span], (usize, usize)),
        check: CheckState,
    },
}

impl RenameRow<'_> {
    fn check(&self) -> CheckState {
        match *self {
            RenameRow::Group { check, .. }
            | RenameRow::File { check, .. }
            | RenameRow::Place { check, .. } => check,
        }
    }
}

/// Что выбрано клавишами: дерево или кнопка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameFocus {
    Tree,
    Button(usize),
}

pub struct RenamePreview<'a> {
    pub title: &'a str,
    pub names: (&'a str, &'a str),
    /// Сколько мест отмечено.
    pub counter: &'a str,
    pub rows: &'a [RenameRow<'a>],
    /// Верх и низ каждой строки дерева от его начала.
    pub edges: &'a [(f64, f64)],
    pub selected: usize,
    /// На сколько пикселей прокручено дерево.
    pub scroll_offset: f64,
    /// Имя файла выбранного места и то, что пишется после него.
    pub place: (&'a str, &'a str),
    pub place_hint: &'a str,
    pub diff: Option<DiffView<'a>>,
    pub note: &'a str,
    /// Отказ, "Только здесь" и замена везде: последняя - основная.
    pub buttons: [&'a str; 3],
    /// Отмеченных мест нет: заменять везде нечего.
    pub nothing_checked: bool,
    pub focus: RenameFocus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenamePreviewSpot {
    Close,
    Row(usize),
    /// Отметка строки.
    Check(usize),
    /// Дерево ниже последней строки: его листает колесо.
    Tree,
    Diff,
    Button(usize),
}

/// Верх и низ строк дерева от его начала; `is_group` - какие из них группы.
pub fn rename_row_edges(style: &UiStyle, is_group: impl Iterator<Item = bool>) -> Vec<(f64, f64)> {
    let mut top = 0;
    let edges = is_group.map(|is_group| {
        let start = top;
        top += style.scale.size(if is_group { GROUP } else { ROW });

        (start as f64, top as f64)
    });

    edges.collect()
}

pub struct RenamePreviewLayout {
    pub rect: Rect,
    close: Rect,
    names_top: i32,
    tree: Rect,
    right: Rect,
    buttons: [Rect; 3],
}

impl RenamePreviewLayout {
    pub fn new(painter: &Painter, buttons: [&str; 3], area: PixelRect) -> Self {
        let scale = painter.style.scale;
        let px = |size: f32| scale.size(size);
        let fit = |size: f32, room: usize| {
            (painter.scaled(size)).min(room as f32 - 2.0 * painter.scaled(MARGIN))
        };
        let (width, height) = (
            fit(WIDTH, area.width).max(0.0).round(),
            fit(HEIGHT, area.height).max(0.0) as usize,
        );
        let left = ((area.width as f32 - width) / 2.0).round();
        let top = (area.height.saturating_sub(height) / 3) as i32;
        let rect = Rect {
            left,
            top,
            width,
            height,
        };
        let inner_left = left + painter.scaled(PAD);
        let inner_right = rect.right() - painter.scaled(PAD);
        let names_top = top + (px(PAD_TOP) + px(HEAD) + px(NAMES_GAP)) as i32;
        let body_top = names_top + (px(NAMES) + px(BODY_GAP)) as i32;
        let buttons_top = top + height as i32 - (px(PAD_BOTTOM) + px(BUTTON)) as i32;
        let body_height = (buttons_top - px(FOOT_GAP) as i32 - body_top).max(0) as usize;
        let room = (inner_right - inner_left - painter.scaled(COLUMN_GAP)).max(0.0);
        let tree_width = (room * TREE_SHARE).round();
        let tree = Rect {
            left: inner_left,
            top: body_top,
            width: tree_width,
            height: body_height,
        };
        let mut button_right = inner_right;
        let mut button_rects = [rect; 3];
        for (index, label) in buttons.into_iter().enumerate().rev() {
            let key = (index == 2).then_some(KeyAction::ListAccept);
            let button_width = painter.solid_width(BUTTON, (None, label, key));
            button_rects[index] = Rect {
                left: button_right - button_width,
                top: buttons_top,
                width: button_width,
                height: px(BUTTON),
            };
            button_right = button_rects[index].left - painter.scaled(BUTTON_GAP);
        }

        RenamePreviewLayout {
            rect,
            close: Rect {
                left: inner_right + painter.scaled(4.0) - painter.scaled(HEAD),
                top: top + px(PAD_TOP) as i32,
                width: painter.scaled(HEAD),
                height: px(HEAD),
            },
            names_top,
            tree,
            right: Rect {
                left: tree.right() + painter.scaled(COLUMN_GAP),
                width: (room - tree_width).max(0.0),
                ..tree
            },
            buttons: button_rects,
        }
    }

    /// Высота видимой части дерева.
    pub fn tree_height(&self, painter: &Painter) -> usize {
        (self.tree.height).saturating_sub(2 * painter.scaled(LIST_PAD) as usize)
    }

    /// Место строк дерева.
    fn rows_rect(&self, painter: &Painter) -> PixelRect {
        let padding = painter.scaled(LIST_PAD);

        PixelRect {
            left: (self.tree.left + padding) as usize,
            top: self.tree.top.max(0) as usize + padding as usize,
            width: (self.tree.width - 2.0 * padding).max(0.0) as usize,
            height: self.tree_height(painter),
        }
    }

    /// Место строк сравнения под шапкой выбранного места.
    pub fn diff_rect(&self, painter: &Painter) -> PixelRect {
        let scale = painter.style.scale;
        let header_height = scale.size(PLACE_HEAD) + scale.size(DIFF_PAD);
        let border = scale.size(1.0);

        PixelRect {
            left: self.right.left as usize + border,
            top: self.right.top.max(0) as usize + header_height,
            width: (self.right.width as usize).saturating_sub(2 * border),
            height: (self.right.height).saturating_sub(header_height + scale.size(DIFF_PAD)),
        }
    }

    pub fn under(
        &self,
        painter: &Painter,
        preview: &RenamePreview,
        at: (f64, f64),
    ) -> Option<RenamePreviewSpot> {
        if self.close.contains(at) {
            return Some(RenamePreviewSpot::Close);
        }
        if let Some(button) = self.buttons.iter().position(|rect| rect.contains(at)) {
            return Some(RenamePreviewSpot::Button(button));
        }
        if self.right.contains(at) {
            return Some(RenamePreviewSpot::Diff);
        }
        if !self.tree.contains(at) {
            return None;
        }
        let rows = self.rows_rect(painter);
        let y = at.1 - rows.top as f64;
        let in_tree = y + preview.scroll_offset;
        let row = (y >= 0.0 && y < rows.height as f64)
            .then(|| (preview.edges.iter()).position(|edges| (edges.0..edges.1).contains(&in_tree)))
            .flatten();
        let Some(row) = row else {
            return Some(RenamePreviewSpot::Tree);
        };
        let check_left = rows.left as f32 + check_left(painter, &preview.rows[row]);
        let gap = painter.scaled(GAP / 2.0);
        let side = painter.style.scale.size(CHECK) as f32;
        let on_check = (check_left - gap..check_left + side + gap).contains(&(at.0 as f32));

        Some(match on_check {
            true => RenamePreviewSpot::Check(row),
            false => RenamePreviewSpot::Row(row),
        })
    }

    pub fn paint(
        &self,
        painter: &mut Painter,
        preview: &RenamePreview,
        hovered: Option<RenamePreviewSpot>,
    ) {
        painter.out.push(Item::Scrim(None));
        painter.float(self.rect, FloatingShape::Dialog);
        self.paint_head(painter, preview, hovered == Some(RenamePreviewSpot::Close));
        for rect in [self.tree, self.right] {
            let (theme, radius) = (painter.style.theme, painter.scaled(RADIUS));
            painter.bordered_rect(
                (rect.left, rect.right()),
                (rect.top, rect.height),
                (radius, 1.0),
                (theme.hair, theme.inset),
            );
        }
        self.paint_tree(painter, preview, hovered);
        self.paint_place(painter, preview);
        self.paint_foot(painter, preview, hovered);
    }

    fn paint_head(&self, painter: &mut Painter, preview: &RenamePreview, close_hovered: bool) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let left = self.rect.left + painter.scaled(PAD);
        let (top, height) = (self.close.top, self.close.height);
        painter.icon(Icon::Type, Size::S16, (left, top, height), theme.text);
        let title_left = left + scale.icon(Size::S16) + painter.scaled(GAP);
        let at = (title_left, scale.centered(Face::Dialog, top, height));
        painter.write(Face::Dialog, preview.title, at, theme.text);
        let ghost = GhostButton {
            rect: self.close,
            radius: 4.0,
            surface: theme.raised,
            hovered: close_hovered,
            is_on: false,
            disabled: false,
        };
        painter.icon_button((Icon::X, theme.muted), ghost);

        let height = scale.size(NAMES);
        let right = self.right.right();
        let counter_left = right - painter.width(Face::Caption, preview.counter);
        let counter_top = scale.centered(Face::Caption, self.names_top, height);
        painter.write(
            Face::Caption,
            preview.counter,
            (counter_left, counter_top),
            theme.dim,
        );
        let arrow_room = 2.0 * painter.scaled(GAP) + scale.icon(Size::S16);
        let room = (counter_left - painter.scaled(GAP) - left - arrow_room).max(0.0);
        let name_top = scale.centered(Face::Mono, self.names_top, height);
        let (old_name, new_name) = preview.names;
        let old_room = (room / 2.0).max(room - painter.width(Face::Mono, new_name));
        let old = painter.fonts.fit(Face::Mono, old_name, old_room, scale);
        painter.out.text(&old, (left, name_top), theme.text);
        let arrow_left = left + old.width() + painter.scaled(GAP);
        painter.icon(
            Icon::ArrowRight,
            Size::S16,
            (arrow_left, self.names_top, height),
            theme.dim,
        );
        let new_left = left + old.width() + arrow_room;
        let new = (painter.fonts).fit(Face::Mono, new_name, room - old.width(), scale);
        painter.out.text(&new, (new_left, name_top), theme.text);
    }

    fn paint_tree(
        &self,
        painter: &mut Painter,
        preview: &RenamePreview,
        hovered: Option<RenamePreviewSpot>,
    ) {
        let rows_rect = self.rows_rect(painter);
        painter.viewport(rows_rect, |painter| {
            for (index, (row, edges)) in preview.rows.iter().zip(preview.edges).enumerate() {
                let top = (edges.0 - preview.scroll_offset).round() as i32;
                let bottom = edges.1 - preview.scroll_offset;
                if bottom <= 0.0 || top >= rows_rect.height as i32 {
                    continue;
                }
                let mark = match (index == preview.selected, preview.focus) {
                    (false, _) => RowState::Plain,
                    (true, RenameFocus::Tree) => RowState::Selected,
                    (true, RenameFocus::Button(_)) => RowState::Shown,
                };
                let is_hovered = matches!(
                    hovered,
                    Some(RenamePreviewSpot::Row(row) | RenamePreviewSpot::Check(row))
                        if row == index
                );
                let on_check = hovered == Some(RenamePreviewSpot::Check(index));
                let width = rows_rect.width as f32;
                paint_row(painter, row, (width, top), (mark, is_hovered, on_check));
            }
        });
    }

    fn paint_place(&self, painter: &mut Painter, preview: &RenamePreview) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let (rect, height) = (self.right, scale.size(PLACE_HEAD));
        let mut left = rect.left + painter.scaled(12.0);
        let (name, about) = preview.place;
        if !name.is_empty() {
            let (icon, color) = painter.file_icon(name, theme.muted);
            painter.icon(icon, Size::S16, (left, rect.top, height), color);
            left += scale.icon(Size::S16) + painter.scaled(GAP);
            let hint_left = rect.right()
                - painter.scaled(12.0)
                - painter.width(Face::Caption, preview.place_hint);
            let caption_top = scale.centered(Face::Caption, rect.top, height);
            painter.write(
                Face::Caption,
                preview.place_hint,
                (hint_left, caption_top),
                theme.dim,
            );
            let room = |left: f32| (hint_left - painter.scaled(GAP) - left).max(0.0);
            let name = painter.fonts.fit(Face::Body, name, room(left), scale);
            let about_left = left + name.width();
            let about = painter
                .fonts
                .fit(Face::Caption, about, room(about_left), scale);
            let name_top = scale.centered(Face::Body, rect.top, height);
            painter.out.text(&name, (left, name_top), theme.text);
            if about.text().chars().count() > 1 {
                painter
                    .out
                    .text(&about, (about_left, caption_top), theme.dim);
            }
        }
        let border = scale.size(1.0);
        painter.out.fill(
            (rect.left, rect.right()),
            rect.top + height as i32 - border as i32,
            border,
            theme.hair,
        );
        if let Some(diff) = &preview.diff {
            let body = self.diff_rect(painter);
            painter.part(body, |painter| {
                diff.paint(painter, (body.width, body.height));
            });
        }
    }

    fn paint_foot(
        &self,
        painter: &mut Painter,
        preview: &RenamePreview,
        hovered: Option<RenamePreviewSpot>,
    ) {
        let (theme, scale) = (painter.style.theme, painter.style.scale);
        let left = self.rect.left + painter.scaled(PAD);
        let first = self.buttons[0];
        let room = first.left - painter.scaled(GAP) - left;
        let note = painter
            .fonts
            .fit(Face::Caption, preview.note, room.max(0.0), scale);
        let note_top = scale.centered(Face::Caption, first.top, first.height);
        painter.out.text(&note, (left, note_top), theme.dim);
        for (index, (label, rect)) in preview.buttons.into_iter().zip(self.buttons).enumerate() {
            let is_primary = index == 2;
            // Пока клавиши у дерева, Enter нажимает основную.
            let has_focus = preview.focus == RenameFocus::Button(index)
                || is_primary && preview.focus == RenameFocus::Tree;
            painter.solid(FilledButton {
                rect,
                kind: match is_primary {
                    true => FilledButtonKind::Primary,
                    false => FilledButtonKind::Secondary,
                },
                surface: theme.raised,
                hovered: hovered == Some(RenamePreviewSpot::Button(index)),
                disabled: is_primary && preview.nothing_checked,
                focus: has_focus && !(is_primary && preview.nothing_checked),
                icon: None,
                label,
                key: is_primary.then_some(KeyAction::ListAccept),
            });
        }
    }
}

/// Левый край отметки строки от края строк дерева.
fn check_left(painter: &Painter, row: &RenameRow) -> f32 {
    painter.scaled(match row {
        RenameRow::Group { .. } => ROW_PAD,
        RenameRow::File { .. } => ROW_PAD + CHEVRON,
        RenameRow::Place { .. } => ROW_PAD + PLACE_INDENT,
    })
}

fn paint_row(
    painter: &mut Painter,
    row: &RenameRow,
    (width, top): (f32, i32),
    (mark, is_hovered, on_check): (RowState, bool, bool),
) {
    let (theme, scale) = (painter.style.theme, painter.style.scale);
    let height = match row {
        RenameRow::Group { .. } => scale.size(GROUP),
        _ => scale.size(ROW_FILL),
    };
    let colors = painter.row(RowBackground {
        rect: Rect {
            left: 0.0,
            top,
            width,
            height,
        },
        mark,
        hovered: is_hovered,
        surface: Surface::Inset,
    });
    let check_side = scale.size(CHECK);
    let check_x = check_left(painter, row);
    let check_place = (check_x, top + (height as i32 - check_side as i32) / 2);
    painter.check_mark(check_place, (row.check(), on_check), colors.fill);
    let left = check_x + check_side as f32 + painter.scaled(GAP);
    let right = width - painter.scaled(ROW_PAD);
    let aside_left = |painter: &mut Painter, text: &str| {
        let aside_left = right - painter.width(Face::Small, text);
        let at = (aside_left, scale.centered(Face::Small, top, height));
        painter.write(Face::Small, text, at, colors.faint);

        aside_left - painter.scaled(GAP)
    };
    match row {
        RenameRow::Group { title, counts, .. } => {
            let end = aside_left(painter, counts);
            let title = painter.fonts.fit(Face::Strong, title, end - left, scale);
            let at = (left, scale.centered(Face::Strong, top, height));
            painter.out.text(&title, at, theme.text);
        }
        RenameRow::File {
            name,
            dir,
            count,
            is_open,
            ..
        } => {
            let end = aside_left(painter, &count.to_string());
            let chevron = match is_open {
                true => Icon::ChevronDown,
                false => Icon::ChevronRight,
            };
            let chevron_left = painter.scaled(ROW_PAD - 2.0);
            painter.icon(
                chevron,
                Size::S16,
                (chevron_left, top, height),
                colors.faint,
            );
            let (icon, icon_color) = painter.file_icon(name, colors.faint);
            painter.icon(icon, Size::S16, (left, top, height), icon_color);
            let name_left = left + scale.icon(Size::S16) + painter.scaled(GAP);
            let name = painter.fonts.fit(Face::Body, name, end - name_left, scale);
            let name_top = scale.centered(Face::Body, top, height);
            painter.out.text(&name, (name_left, name_top), theme.text);
            let dir_left = name_left + name.width() + painter.scaled(4.0);
            let dir = (painter.fonts).fit_start(Face::Caption, dir, end - dir_left, scale);
            if !matches!(dir.text(), "" | "…") {
                let dir_top = scale.centered(Face::Caption, top, height);
                painter.out.text(&dir, (dir_left, dir_top), colors.faint);
            }
        }
        RenameRow::Place { line, code, .. } => {
            let number = line.to_string();
            let number_right = left + painter.scaled(LINE_NUMBER);
            let number_left = number_right - painter.width(Face::Small, &number);
            let number_top = scale.centered(Face::Small, top, height);
            painter.write(
                Face::Small,
                &number,
                (number_left, number_top),
                colors.faint,
            );
            let code_left = number_right + painter.scaled(GAP);
            let code_top = scale.centered(Face::Mono, top, height);
            painter.code_in_row(*code, (code_left, code_top), right - code_left);
        }
    }
}

impl Painter<'_> {
    /// Рисует отметку с левым верхним углом (`left`, `top`); у частичной вместо галочки минус.
    fn check_mark(
        &mut self,
        (left, top): (f32, i32),
        (check, hovered): (CheckState, bool),
        surface: u32,
    ) {
        if check != CheckState::Mixed {
            return self.check_box((left, top), (check == CheckState::On, hovered), surface);
        }
        let theme = &self.style.theme;
        let side = self.style.scale.size(CHECK);
        let fill = match hovered {
            true => theme.primary_hover,
            false => theme.primary,
        };
        let edges = (left, left + side as f32);
        self.out.round(edges, (top, side), self.scaled(4.0), fill);
        let x = left + (side as f32 - self.style.scale.icon(Size::S12)) / 2.0;
        self.icon(Icon::Minus, Size::S12, (x, top, side), theme.on_primary);
    }
}
