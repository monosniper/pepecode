//! Архив: карточка с кнопкой распаковки и таблица файлов.

use crate::{
    draw::{
        Face, Icon, PixelRect, Rect, Size,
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
    /// Кнопка распаковки с подписью `label` в месте шириной `width`: справа в карточке.
    pub fn unpack_button_rect(&self, width: usize, label: &str) -> Rect {
        let scale = self.style.scale;
        let wide = self.solid_width(archive::BUTTON, (None, label, None));
        let right = width as f32 - self.scaled(MARGIN + CARD_PAD);
        let tall = scale.size(archive::BUTTON);
        let card = card_height(scale.ui);

        Rect {
            left: right - wide,
            top: (scale.size(MARGIN) + (card - tall) / 2) as i32,
            width: wide,
            height: tall,
        }
    }

    /// Архив `sheet` во всё место `(width, height)`; кнопка распаковки под указателем - `hovered`.
    pub fn archive(&mut self, (width, height): (usize, usize), sheet: ArchiveView, hovered: bool) {
        let (scale, theme) = (self.style.scale, &self.style.theme);
        let (background, strong, hair) = (theme.background, theme.strong, theme.hair);
        let (dim, text, muted) = (theme.dim, theme.text, theme.muted);
        self.out.fill((0.0, width as f32), 0, height, background);
        let margin = self.scaled(MARGIN);
        let (left, right) = (margin, width as f32 - margin);
        let ring = scale.size(1.0);
        let radius = self.scaled(RADIUS);
        let card = card_height(scale.ui);
        let top = scale.size(MARGIN) as i32;
        let framed = |painter: &mut Painter, top: i32, tall: usize, color| {
            let ring = (radius, ring as f32);
            painter.bordered_rect((left, right), (top, tall), ring, (color, background));
        };
        framed(self, top, card, strong);
        let badge = scale.size(BADGE);
        let x = left + self.scaled(16.0);
        let badge_top = top + scale.size(CARD_PAD) as i32;
        self.icon_badge((x, badge_top), (Icon::Archive, dim));
        let x = x + badge as f32 + self.scaled(12.0);
        let lines = scale.line(Face::Strong) + scale.size(2.0) + scale.line(Face::Small);
        let y = badge_top + (badge as i32 - lines as i32) / 2;
        self.write(Face::Strong, sheet.name, (x, y), text);
        let y = y + (scale.line(Face::Strong) + scale.size(2.0)) as i32;
        self.write(Face::Small, sheet.summary, (x, y), muted);
        let solid = FilledButton {
            rect: self.unpack_button_rect(width, sheet.button),
            kind: FilledButtonKind::Primary,
            surface: background,
            hovered: hovered && !sheet.busy,
            disabled: sheet.busy,
            focus: false,
            icon: None,
            label: sheet.button,
            key: None,
        };
        self.solid(solid);
        let table = top + (card + scale.size(BETWEEN)) as i32;
        let bottom = height as i32 - scale.size(MARGIN) as i32;
        if bottom <= table {
            return;
        }
        framed(self, table, (bottom - table) as usize, hair);
        let row = row_height(scale.ui);
        let pad = self.scaled(CELL_PAD);
        let head = scale.centered(Face::Label, table, row);
        self.write(Face::Label, t(UiText::Name), (left + pad, head), dim);
        let size_right = right - pad;
        let at = (size_right - self.width(Face::Label, t(UiText::Size)), head);
        self.write(Face::Label, t(UiText::Size), at, dim);
        let rule = table + row as i32;
        let edges = (left + ring as f32, right - ring as f32);
        self.out.fill(edges, rule, ring, hair);
        let from = (rule + ring as i32).max(0) as usize;
        let rows = (bottom as usize).saturating_sub(from + ring);
        let part = PixelRect {
            left: left as usize + ring,
            top: from,
            width: (right - left) as usize,
            height: rows,
        };
        self.part(part, |painter| {
            if let Some(notice) = sheet.notice {
                return painter.notice((part.width, part.height), notice);
            }
            let pad = pad - ring as f32;
            let size_right = size_right - left - ring as f32;
            for (index, y) in visible_rows(sheet.top, row, rows, sheet.entries.len()) {
                let (path, shown) = &sheet.entries[index];
                let (folder, name) = match path.rfind('/') {
                    Some(at) => path.split_at(at + 1),
                    None => ("", path.as_str()),
                };
                let (icon, color) = painter.file_icon(name, dim);
                painter.icon(icon, Size::S16, (pad, y, row), color);
                let mut x = pad + scale.icon(Size::S16) + painter.scaled(ICON_GAP);
                let text_top = scale.centered(Face::Body, y, row);
                x += painter.write(Face::Body, folder, (x, text_top), dim);
                painter.write(Face::Body, name, (x, text_top), text);
                let at = (
                    size_right - painter.width(Face::Small, shown),
                    scale.centered(Face::Small, y, row),
                );
                painter.write(Face::Small, shown, at, muted);
            }
        });
    }
}

/// Поля карточки и таблицы от краёв просмотра (`space-4`), промежуток между ними (`space-3`).
pub(crate) const MARGIN: f32 = 16.0;
pub(crate) const BETWEEN: f32 = 12.0;
/// Карточка: поля, скругление (`radius-lg`).
pub(crate) const CARD_PAD: f32 = 12.0;
pub(crate) const RADIUS: f32 = 10.0;
/// Высота кнопки распаковки.
pub(crate) const BUTTON: f32 = 28.0;
/// Поля строк таблицы и промежуток значка и имени.
pub(crate) const CELL_PAD: f32 = 12.0;
pub(crate) const ICON_GAP: f32 = 6.0;

/// Что рисуется во вкладке архива.
pub struct ArchiveView<'a> {
    pub name: &'a str,
    pub summary: &'a str,
    pub button: &'a str,
    /// Идёт распаковка: кнопка отключена.
    pub busy: bool,
    /// Файлы: путь и подпись размера.
    pub entries: &'a [(String, String)],
    /// Прокрутка таблицы в строках.
    pub top: f64,
    /// Надпись на месте таблицы: список читается или не прочитан.
    pub notice: Option<&'a Notice>,
}

/// Высота карточки при масштабе `scale`.
pub(crate) fn card_height(scale: f32) -> usize {
    2 * scaled(CARD_PAD, scale) + scaled(BADGE, scale)
}

/// Верх строк таблицы: под карточкой и шапкой таблицы.
pub(crate) fn list_top(scale: f32) -> usize {
    scaled(MARGIN, scale) + card_height(scale) + scaled(BETWEEN, scale) + row_height(scale)
}

/// Сколько строк таблицы архива помещается в области `rect`.
pub fn archive_rows(rect: PixelRect, scale: f32) -> usize {
    let room = rect
        .height
        .saturating_sub(list_top(scale) + scaled(MARGIN, scale));

    room / row_height(scale)
}
