//! Вкладки панели в режиме MR: изменённые файлы запроса по директориям и его коммиты.

use super::{
    CommitRow, FieldState, Painter, RowBackground, RowState, Surface,
    changes::{status_color, status_letter},
    field::FieldBorder,
};
use crate::{
    draw::{Face, FieldLayout, Fit, Icon, InputView, Rect, Size},
    git_status::GitStatus,
    text::{UiText, t},
};
use pepe_core::ShownName;

/// Размеры при масштабе 1: строка файла и директории, строка коммита с промежутком, поля, буква
/// состояния, поле фильтра с отступами.
const ROW: f32 = 24.0;
const COMMIT: f32 = 52.0;
const COMMIT_GAP: f32 = 1.0;
const SPACE: f32 = 6.0;
const PAD: f32 = 8.0;
const GAP: f32 = 4.0;
const LETTER: f32 = 14.0;
const FILE_LEFT: f32 = 40.0;
const FILTER: f32 = 28.0;
const FILTER_MARGIN: f32 = 8.0;
const FIELD_TEXT: f32 = 28.0;

pub enum RequestPanelRow<'a> {
    Folder {
        path: ShownName<'a>,
        is_open: bool,
        /// Сколько файлов; пустая - число не показано.
        count: &'a str,
    },
    File {
        name: ShownName<'a>,
        status: GitStatus,
        lines: (usize, usize),
    },
}

/// Высота строк вкладок: файлов и коммитов.
pub fn request_row_heights(painter: &Painter) -> (usize, usize) {
    let scale = painter.style.scale;

    (scale.size(ROW), scale.size(COMMIT) + scale.size(COMMIT_GAP))
}

/// Место поля фильтра и высота, которую оно занимает над списком шириной `width`.
pub fn request_filter(painter: &Painter, width: usize) -> (FieldLayout, usize) {
    let margin = painter.scaled(FILTER_MARGIN);
    let rect = Rect {
        left: margin,
        top: painter.style.scale.size(GAP) as i32,
        width: (width as f32 - 2.0 * margin).max(0.0),
        height: painter.style.scale.size(FILTER),
    };
    let left = rect.left + painter.scaled(FIELD_TEXT);
    let layout = FieldLayout {
        rect,
        text: (left, (rect.right() - painter.scaled(PAD) - left).max(0.0)),
        face: Face::Body,
        frame: Some(FieldBorder {
            radius: 6.0,
            surface_color: painter.style.theme.chrome,
        }),
    };
    let height = painter.style.scale.size(GAP + FILTER + FILTER_MARGIN);

    (layout, height)
}

impl Painter<'_> {
    pub fn request_filter(&mut self, width: usize, input: InputView, has_focus: bool) {
        let theme = self.style.theme;
        let (layout, _) = request_filter(self, width);
        let rect = layout.rect;
        let is_empty = input.text.is_empty();
        let state = FieldState {
            focus: has_focus,
            ..FieldState::default()
        };
        self.field(layout, input, state);
        let icon_row = (rect.left + self.scaled(PAD), rect.top, rect.height);
        self.icon(Icon::Search, Size::S16, icon_row, theme.dim);
        if is_empty {
            self.field_hint(layout, t(UiText::FilterByPath));
        }
    }

    fn request_row_background(
        &mut self,
        (width, top, height): (usize, i32, usize),
        (mark, hovered): (RowState, bool),
    ) -> (Rect, u32) {
        let space = self.scaled(SPACE);
        let rect = Rect {
            left: space,
            top,
            width: width as f32 - 2.0 * space,
            height,
        };
        let colors = self.row(RowBackground {
            rect,
            mark,
            hovered,
            surface: Surface::Chrome,
        });

        (rect, colors.faint)
    }

    /// Рисует строку вкладки "Изменения MR" с верхом `top`.
    pub fn request_file(
        &mut self,
        row: &RequestPanelRow,
        (width, top): (usize, i32),
        marks: (RowState, bool),
    ) {
        let (theme, scale) = (self.style.theme, self.style.scale);
        let height = scale.size(ROW);
        let (rect, faint) = self.request_row_background((width, top, height), marks);
        let left = rect.left + self.scaled(GAP);
        let right = rect.right() - self.scaled(PAD);
        match row {
            RequestPanelRow::Folder {
                path,
                is_open,
                count,
            } => {
                let (chevron, folder) = match is_open {
                    true => (Icon::ChevronDown, Icon::FolderOpen),
                    false => (Icon::ChevronRight, Icon::Folder),
                };
                self.icon(chevron, Size::S12, (left, top, height), theme.dim);
                let folder_left = left + scale.icon(Size::S12) + self.scaled(GAP);
                self.icon(folder, Size::S16, (folder_left, top, height), theme.dim);
                let text_left = folder_left + scale.icon(Size::S16) + self.scaled(GAP);
                let row_of = |edges| (edges, top, height);
                let count_row = row_of((text_left, right));
                let count_left = self.row_aside((Face::Small, count), count_row, faint);
                let row = row_of((text_left, count_left - self.scaled(PAD)));
                self.write_name((Face::Body, path), row, Fit::CutEnd, theme.text);
            }
            RequestPanelRow::File {
                name,
                status,
                lines,
            } => {
                let color = status_color(&theme, *status);
                let letter_left = right - self.scaled(LETTER);
                let row_of = |edges| (edges, top, height);
                let letter = (Face::Small, status_letter(*status));
                self.write_row(letter, row_of((letter_left, right)), Fit::CutEnd, color);
                let totals_right = letter_left - self.scaled(GAP);
                let totals_left = self.line_totals(*lines, ((left, totals_right), top, height));
                let icon_left = left + self.scaled(FILE_LEFT) - scale.icon(Size::S16);
                let (icon, icon_color) = self.file_icon(&name.text, faint);
                self.icon(icon, Size::S16, (icon_left, top, height), icon_color);
                let name_left = left + self.scaled(FILE_LEFT + GAP);
                let name_row = row_of((name_left, totals_left - self.scaled(PAD)));
                let label_width = self.write_name((Face::Body, name), name_row, Fit::CutEnd, color);
                if *status == GitStatus::Deleted {
                    let middle = top + height as i32 / 2;
                    let edges = (name_left, name_left + label_width);
                    self.out.fill(edges, middle, scale.size(1.0), color);
                }
            }
        }
    }

    /// Рисует строку вкладки "Коммиты" с верхом `top`; `lines` - сколько строк он добавил и удалил.
    pub fn request_commit(
        &mut self,
        (row, lines): (&CommitRow, (usize, usize)),
        (width, top): (usize, i32),
        marks: (RowState, bool),
    ) {
        let height = self.style.scale.size(COMMIT);
        let right = width as f32 - self.scaled(SPACE + PAD);
        let texts = [format!("+{}", lines.0), format!("-{}", lines.1)];
        let widths = texts.iter().map(|text| self.width(Face::Small, text));
        let reserved = widths.sum::<f32>() + 2.0 * self.scaled(PAD);
        self.commit_row(row, (width as f32, top, height, reserved), marks);
        self.line_totals(lines, ((0.0, right), top, height));
    }
}
