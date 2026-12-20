//! Архив: карточка с кнопкой распаковки и таблица файлов.

use crate::{
    draw::{
        Area, Face, Icon, Rect, Size,
        geom::size,
        icons::BADGE,
        pen::{
            Fill, Pen, Solid,
            files::tree::row_height,
            viewer::{Notice, archive},
            visible_rows,
        },
    },
    text::{Text, t},
};

impl Pen<'_> {
    /// Кнопка распаковки с подписью `label` в месте шириной `width`: справа в карточке.
    pub fn unpack_place(&self, width: usize, label: &str) -> Rect {
        let scale = self.look.scale;
        let wide = self.solid_width(archive::BUTTON, (None, label, None));
        let right = width as f32 - self.ui(MARGIN + CARD_PAD);
        let tall = scale.size(archive::BUTTON);
        let card = card_height(scale.ui);

        Rect {
            left: right - wide,
            top: (scale.size(MARGIN) + (card - tall) / 2) as i32,
            width: wide,
            height: tall,
        }
    }

    /// Архив `sheet` во всё место `(width, height)`; кнопка распаковки под указателем - `lit`.
    pub fn archive(&mut self, (width, height): (usize, usize), sheet: ArchiveSheet, lit: bool) {
        let (scale, theme) = (self.look.scale, &self.look.theme);
        let (background, strong, hair) = (theme.background, theme.strong, theme.hair);
        let (dim, text, muted) = (theme.dim, theme.text, theme.muted);
        self.out.fill((0.0, width as f32), 0, height, background);
        let margin = self.ui(MARGIN);
        let (left, right) = (margin, width as f32 - margin);
        let ring = scale.size(1.0);
        let radius = self.ui(RADIUS);
        let card = card_height(scale.ui);
        let top = scale.size(MARGIN) as i32;
        let framed = |pen: &mut Pen, top: i32, tall: usize, color| {
            let ring = (radius, ring as f32);
            pen.ringed((left, right), (top, tall), ring, (color, background));
        };
        framed(self, top, card, strong);
        let badge = scale.size(BADGE);
        let x = left + self.ui(16.0);
        let badge_top = top + scale.size(CARD_PAD) as i32;
        self.icon_badge((x, badge_top), (Icon::Archive, dim));
        let x = x + badge as f32 + self.ui(12.0);
        let lines = scale.line(Face::Strong) + scale.size(2.0) + scale.line(Face::Small);
        let y = badge_top + (badge as i32 - lines as i32) / 2;
        self.write(Face::Strong, sheet.name, (x, y), text);
        let y = y + (scale.line(Face::Strong) + scale.size(2.0)) as i32;
        self.write(Face::Small, sheet.summary, (x, y), muted);
        let solid = Solid {
            rect: self.unpack_place(width, sheet.button),
            kind: Fill::Primary,
            surface: background,
            lit: lit && !sheet.busy,
            disabled: sheet.busy,
            focus: false,
            sign: None,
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
        let pad = self.ui(CELL_PAD);
        let head = scale.centered(Face::Label, table, row);
        self.write(Face::Label, t(Text::Name), (left + pad, head), dim);
        let size_right = right - pad;
        let at = (size_right - self.width(Face::Label, t(Text::Size)), head);
        self.write(Face::Label, t(Text::Size), at, dim);
        let rule = table + row as i32;
        let edges = (left + ring as f32, right - ring as f32);
        self.out.fill(edges, rule, ring, hair);
        let from = (rule + ring as i32).max(0) as usize;
        let rows = (bottom as usize).saturating_sub(from + ring);
        let part = Area {
            left: left as usize + ring,
            top: from,
            width: (right - left) as usize,
            height: rows,
        };
        self.part(part, |pen| {
            if let Some(notice) = sheet.notice {
                return pen.notice((part.width, part.height), notice);
            }
            let pad = pad - ring as f32;
            let size_right = size_right - left - ring as f32;
            for (index, y) in visible_rows(sheet.top, row, rows, sheet.entries.len()) {
                let (path, shown) = &sheet.entries[index];
                let (folder, name) = match path.rfind('/') {
                    Some(at) => path.split_at(at + 1),
                    None => ("", path.as_str()),
                };
                let (sign, color) = pen.file_icon(name, dim);
                pen.icon(sign, Size::S16, (pad, y, row), color);
                let mut x = pad + scale.icon(Size::S16) + pen.ui(ICON_GAP);
                let text_top = scale.centered(Face::Body, y, row);
                x += pen.write(Face::Body, folder, (x, text_top), dim);
                pen.write(Face::Body, name, (x, text_top), text);
                let at = (
                    size_right - pen.width(Face::Small, shown),
                    scale.centered(Face::Small, y, row),
                );
                pen.write(Face::Small, shown, at, muted);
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
pub struct ArchiveSheet<'a> {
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
    2 * size(CARD_PAD, scale) + size(BADGE, scale)
}

/// Верх строк таблицы: под карточкой и шапкой таблицы.
pub(crate) fn list_top(scale: f32) -> usize {
    size(MARGIN, scale) + card_height(scale) + size(BETWEEN, scale) + row_height(scale)
}

/// Сколько строк таблицы архива помещается в области `area`.
pub fn archive_rows(area: Area, scale: f32) -> usize {
    let room = area
        .height
        .saturating_sub(list_top(scale) + size(MARGIN, scale));

    room / row_height(scale)
}
