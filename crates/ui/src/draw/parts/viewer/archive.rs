//! Просмотр архива: карточка с кнопкой распаковки и таблица файлов.

use crate::{
    draw::{
        Face, Fit, Icon, PixelRect, Rect, Size,
        geom::scaled,
        icons::BADGE,
        parts::{
            FilledButton, FilledButtonKind, Painter,
            files::tree::row_height,
            viewer::{Notice, archive},
            visible_rows,
        },
    },
    text::{UiText, t},
};

impl Painter<'_> {
    /// Место кнопки распаковки с подписью `label`: она стоит справа в карточке, ширина просмотра -
    /// `width`.
    pub fn unpack_button_rect(&self, width: usize, label: &str) -> Rect {
        let scale = self.style.scale;
        let right = width as f32 - self.scaled(MARGIN + CARD_PAD);
        // В узком просмотре кнопка делит карточку с именем пополам.
        let half = ((right - self.scaled(MARGIN + CARD_PAD)) / 2.0).max(0.0);
        let button_width = self
            .solid_width(archive::BUTTON, (None, label, None))
            .min(half);
        let button_height = scale.size(archive::BUTTON);
        let card_height = card_height(scale.ui);

        Rect {
            left: right - button_width,
            top: (scale.size(MARGIN) + (card_height - button_height) / 2) as i32,
            width: button_width,
            height: button_height,
        }
    }

    /// Рисует просмотр архива `archive` размера `(width, height)`; `is_hovered` - указатель на
    /// кнопке распаковки.
    pub fn archive(
        &mut self,
        (width, height): (usize, usize),
        archive: ArchiveView,
        is_hovered: bool,
    ) {
        let (scale, theme) = (self.style.scale, &self.style.theme);
        let (background, card_border, table_border) = (theme.background, theme.strong, theme.hair);
        let (dim, text, muted) = (theme.dim, theme.text, theme.muted);
        self.out.fill((0.0, width as f32), 0, height, background);
        let margin = self.scaled(MARGIN);
        let (left, right) = (margin, width as f32 - margin);
        let border = scale.size(1.0);
        let radius = self.scaled(RADIUS);
        let card_height = card_height(scale.ui);
        let top = scale.size(MARGIN) as i32;
        let paint_frame = |painter: &mut Painter, top: i32, height: usize, color| {
            let border = (radius, border as f32);
            painter.bordered_rect((left, right), (top, height), border, (color, background));
        };
        paint_frame(self, top, card_height, card_border);
        let badge_side = scale.size(BADGE);
        let badge_left = left + self.scaled(16.0);
        let badge_top = top + scale.size(CARD_PAD) as i32;
        self.icon_badge((badge_left, badge_top), (Icon::Archive, dim));
        let text_left = badge_left + badge_side as f32 + self.scaled(12.0);
        let text_height = scale.line(Face::Strong) + scale.size(2.0) + scale.line(Face::Small);
        let text_top = badge_top + (badge_side as i32 - text_height as i32) / 2;
        let button = self.unpack_button_rect(width, archive.button);
        let text_right = button.left - self.scaled(12.0);
        let text_row = |face, top| ((text_left, text_right), top, scale.line(face));
        let name_row = text_row(Face::Strong, text_top);
        self.write_row((Face::Strong, archive.name), name_row, Fit::CutEnd, text);
        let text_top = text_top + (scale.line(Face::Strong) + scale.size(2.0)) as i32;
        let summary_row = text_row(Face::Small, text_top);
        self.write_row(
            (Face::Small, archive.summary),
            summary_row,
            Fit::CutEnd,
            muted,
        );
        let unpack_button = FilledButton {
            rect: button,
            kind: FilledButtonKind::Primary,
            surface: background,
            hovered: is_hovered && !archive.busy,
            disabled: archive.busy,
            focus: false,
            icon: None,
            label: archive.button,
            key: None,
        };
        self.solid(unpack_button);
        let table_top = top + (card_height + scale.size(BETWEEN)) as i32;
        let bottom = height as i32 - scale.size(MARGIN) as i32;
        if bottom <= table_top {
            return;
        }
        paint_frame(self, table_top, (bottom - table_top) as usize, table_border);
        let row_height = row_height(scale.ui);
        let padding = self.scaled(CELL_PAD);
        let size_right = right - padding;
        let row_of = |edges| (edges, table_top, row_height);
        let size_row = row_of((left + padding, size_right));
        let size_left = self.row_aside((Face::Label, t(UiText::Size)), size_row, dim);
        let name_row = row_of((left + padding, size_left - padding));
        self.write_row((Face::Label, t(UiText::Name)), name_row, Fit::CutEnd, dim);
        let divider_top = table_top + row_height as i32;
        let edges = (left + border as f32, right - border as f32);
        self.out.fill(edges, divider_top, border, table_border);
        let rows_top = (divider_top + border as i32).max(0) as usize;
        let rows_height = (bottom as usize).saturating_sub(rows_top + border);
        let rows_area = PixelRect {
            left: left as usize + border,
            top: rows_top,
            width: (right - left) as usize,
            height: rows_height,
        };
        if let Some(notice) = archive.notice {
            let size = (rows_area.width, rows_area.height);

            return self.part(rows_area, |painter| painter.notice(size, notice));
        }
        self.viewport(rows_area, |painter| {
            let padding = padding - border as f32;
            let size_right = size_right - left - border as f32;
            for (index, row_top) in
                visible_rows(archive.top, row_height, rows_height, archive.entries.len())
            {
                let (path, size_label) = &archive.entries[index];
                let (folder, name) = match path.rfind('/') {
                    Some(split_at) => path.split_at(split_at + 1),
                    None => ("", path.as_str()),
                };
                let (icon, color) = painter.file_icon(name, dim);
                painter.icon(icon, Size::S16, (padding, row_top, row_height), color);
                let left = padding + scale.icon(Size::S16) + painter.scaled(ICON_GAP);
                let row_of = |edges| (edges, row_top, row_height);
                let size = (Face::Small, &**size_label);
                let size_left = painter.row_aside(size, row_of((left, size_right)), muted);
                let right = size_left - padding;
                // Имя важнее директории, в которой файл лежит.
                let name_width = painter.width(Face::Body, name).min((right - left).max(0.0));
                let folder_row = row_of((left, right - name_width));
                let folder = (Face::Body, folder);
                let name_left = left + painter.write_row(folder, folder_row, Fit::CutStart, dim);
                let name_row = row_of((name_left, right));
                painter.write_row((Face::Body, name), name_row, Fit::CutEnd, text);
            }
        });
    }
}

/// Поля от карточки и таблицы до краёв просмотра (`space-4`) и промежуток между карточкой и
/// таблицей (`space-3`).
pub(crate) const MARGIN: f32 = 16.0;
pub(crate) const BETWEEN: f32 = 12.0;
/// Поля карточки и её скругление (`radius-lg`).
pub(crate) const CARD_PAD: f32 = 12.0;
pub(crate) const RADIUS: f32 = 10.0;
/// Высота кнопки распаковки.
pub(crate) const BUTTON: f32 = 28.0;
/// Поля строк таблицы и промежуток между значком и именем.
pub(crate) const CELL_PAD: f32 = 12.0;
pub(crate) const ICON_GAP: f32 = 6.0;

/// Что показывает вкладка архива.
pub struct ArchiveView<'a> {
    pub name: &'a str,
    pub summary: &'a str,
    pub button: &'a str,
    /// Идёт распаковка: кнопка отключена.
    pub busy: bool,
    /// Файлы архива: путь и подпись с размером.
    pub entries: &'a [(String, String)],
    /// До какой строки прокручена таблица.
    pub top: f64,
    /// Надпись вместо таблицы: список ещё читается или его не удалось прочитать.
    pub notice: Option<&'a Notice>,
}

/// Высота карточки при масштабе `scale`.
pub(crate) fn card_height(scale: f32) -> usize {
    2 * scaled(CARD_PAD, scale) + scaled(BADGE, scale)
}

/// Верх строк таблицы: они стоят под карточкой и шапкой таблицы.
pub(crate) fn list_top(scale: f32) -> usize {
    scaled(MARGIN, scale) + card_height(scale) + scaled(BETWEEN, scale) + row_height(scale)
}

/// Сколько строк таблицы архива помещается в области `rect`.
pub fn archive_rows(rect: PixelRect, scale: f32) -> usize {
    let list_height = rect
        .height
        .saturating_sub(list_top(scale) + scaled(MARGIN, scale));

    list_height / row_height(scale)
}
