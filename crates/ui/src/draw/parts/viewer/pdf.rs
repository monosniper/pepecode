//! Просмотр PDF: страницы и полоса миниатюр.

use std::collections::HashMap;
use std::sync::Arc;

use crate::{
    draw::{Face, FloatingShape, Item, Rect, parts::Painter},
    picture::Picture,
    text::Phrase,
};

impl Painter<'_> {
    /// Рисует страницы `pages` во всё место `(width, height)` на фоне `inset`, обводя каждую
    /// линией. Пока страница не нарисована в нужной ширине, вместо неё стоит белый лист с номером.
    pub fn pdf(&mut self, (width, height): (usize, usize), pages: PdfPages) {
        let PdfPages {
            page_spans: rows,
            page_pictures,
            left,
            width: page_width,
            top,
        } = pages;
        let (scale, theme) = (self.style.scale, &self.style.theme);
        let (inset, hair_color) = (theme.inset, theme.hair);
        self.out.fill((0.0, width as f32), 0, height, inset);
        let top = top.round() as i64;
        let border = scale.size(1.0);
        for (page, &(page_top, page_height)) in rows.iter().enumerate() {
            let row_top = page_top as i64 - top;
            if row_top + page_height as i64 <= 0 || row_top >= height as i64 {
                continue;
            }
            self.out.push(Item::Shadow {
                edges: (left as f32, (left + page_width) as f32),
                top: row_top as i32,
                height: page_height,
                shape: FloatingShape::Page,
            });
            let border_left = left.saturating_sub(border) as f32;
            let border_edges = (border_left, (left + page_width + border) as f32);
            self.out.fill(
                border_edges,
                row_top as i32 - border as i32,
                page_height + 2 * border,
                hair_color,
            );
            let picture = page_pictures
                .get(&page)
                .filter(|(drawn_width, _)| *drawn_width == page_width);
            let Some((_, picture)) = picture else {
                let page_edges = (left as f32, (left + page_width) as f32);
                self.out
                    .fill(page_edges, row_top as i32, page_height, 0xffffff);
                let label = Phrase::Page(page + 1).to_string();
                let label_left =
                    left as f32 + (page_width as f32 - self.width(Face::Small, &label)) / 2.0;
                let label_top = scale.centered(Face::Small, row_top as i32, page_height);
                self.write(Face::Small, &label, (label_left, label_top), 0x808080);
                continue;
            };
            self.out.push(Item::Page {
                picture: Arc::clone(picture),
                rows: picture.height.min(page_height),
                at: (left, row_top),
            });
        }
    }

    /// Места миниатюр полосы `strip`, которые видны в просмотре размера `(width, height)`. Каждое -
    /// номер страницы и место миниатюры вместе с номером под ней.
    pub fn thumbnail_rects(
        &self,
        (width, height): (usize, usize),
        strip: &PdfStrip,
    ) -> Vec<(usize, Rect)> {
        let scale = self.style.scale;
        let label_height = scale.line(Face::Small);
        let gap = scale.size(4.0);
        let top = strip.top.round() as i64;
        let left = strip.left as f32;
        (strip.page_spans.iter().enumerate())
            .filter_map(|(page, &(thumb_top, thumb_height))| {
                let y = thumb_top as i64 - top;
                let is_hidden =
                    y + (thumb_height + gap + label_height) as i64 <= 0 || y >= height as i64;
                let rect = Rect {
                    left,
                    top: y as i32,
                    width: width as f32 - left,
                    height: thumb_height + gap + label_height,
                };
                (!is_hidden).then_some((page, rect))
            })
            .collect()
    }

    /// Рисует полосу миниатюр `strip` до правого края места `(width, height)`, на фоне панели и с
    /// чертой слева. Каждая миниатюра обведена: текущая страница - линией толщиной 2 цвета
    /// `accent`, та, что под указателем (`hovered`), - яркой линией. Под миниатюрой стоит номер.
    pub fn pdf_strip(
        &mut self,
        (width, height): (usize, usize),
        strip: PdfStrip,
        hovered: Option<usize>,
    ) {
        let (scale, theme) = (self.style.scale, &self.style.theme);
        let (background, hair_color) = (theme.background, theme.hair);
        let (accent, dim, text) = (theme.accent, theme.dim, theme.text);
        let gap = scale.size(4.0);
        let thumb_rects = self.thumbnail_rects((width, height), &strip);
        let PdfStrip {
            page_spans: rows,
            thumbs,
            left,
            width: thumb_width,
            pad: padding,
            current,
            ..
        } = strip;
        self.out
            .fill((left as f32, width as f32), 0, height, background);
        let border = scale.size(1.0);
        self.out
            .fill((left as f32, (left + border) as f32), 0, height, hair_color);
        let thumb_left = left + padding;
        for (page, rect) in thumb_rects {
            let (thumb_top, thumb_height) = (i64::from(rect.top), rows[page].1);
            let (outline, color) = match (page == current, hovered == Some(page)) {
                (true, _) => (scale.size(2.0), accent),
                (false, true) => (border, dim),
                _ => (border, hair_color),
            };
            let edges = (
                (thumb_left - outline) as f32,
                (thumb_left + thumb_width + outline) as f32,
            );
            self.out.fill(
                edges,
                thumb_top as i32 - outline as i32,
                thumb_height + 2 * outline,
                color,
            );
            match thumbs.get(&page) {
                Some(picture) => self.out.push(Item::Page {
                    picture: Arc::clone(picture),
                    rows: picture.height.min(thumb_height),
                    at: (thumb_left, thumb_top),
                }),
                None => self.out.fill(
                    (thumb_left as f32, (thumb_left + thumb_width) as f32),
                    thumb_top as i32,
                    thumb_height,
                    0xffffff,
                ),
            }
            let number = (page + 1).to_string();
            let number_left =
                thumb_left as f32 + (thumb_width as f32 - self.width(Face::Small, &number)) / 2.0;
            let color = if page == current { text } else { dim };
            let at = (
                number_left,
                (thumb_top + (thumb_height + gap) as i64) as i32,
            );
            self.write(Face::Small, &number, at, color);
        }
    }
}

/// Страницы PDF для рисования.
pub struct PdfPages<'a> {
    /// Верх и высота каждой страницы в пикселях.
    pub page_spans: &'a [(usize, usize)],
    /// Нарисованные страницы: в какой ширине нарисована и её картинка.
    pub page_pictures: &'a HashMap<usize, (usize, Arc<Picture>)>,
    /// Левый край и ширина страниц.
    pub left: usize,
    pub width: usize,
    /// На сколько пикселей прокручены страницы.
    pub top: f64,
}

/// Полоса миниатюр PDF для рисования.
pub struct PdfStrip<'a> {
    /// Верх и высота каждой миниатюры в пикселях.
    pub page_spans: &'a [(usize, usize)],
    pub thumbs: &'a HashMap<usize, Arc<Picture>>,
    /// Левый край полосы, ширина миниатюр и отступ до них.
    pub left: usize,
    pub width: usize,
    pub pad: usize,
    /// На сколько пикселей прокручена полоса.
    pub top: f64,
    pub current: usize,
}
