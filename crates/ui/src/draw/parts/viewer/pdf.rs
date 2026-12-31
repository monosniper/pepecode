//! Просмотр PDF: страницы и полоса миниатюр.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use crate::{
    draw::{Face, FloatingShape, Item, Rect, parts::Painter},
    picture::Picture,
    text::Phrase,
};

impl Painter<'_> {
    /// Рисует страницы `pages` во всё место `(width, height)` на фоне `inset`, обводя каждую
    /// линией. Пока страница не нарисована в нужной ширине, вместо неё стоит белый лист с номером, а если
    /// нарисовать её не удалось, лист говорит об этом.
    pub fn pdf(&mut self, (area_width, height): (usize, usize), pages: PdfPages) {
        let PdfPages {
            page_spans: rows,
            page_pictures,
            failed_pages,
            left,
            width,
            top,
        } = pages;
        let (scale, theme) = (self.style.scale, &self.style.theme);
        let (inset, hair_color) = (theme.inset, theme.hair);
        self.out.fill((0.0, area_width as f32), 0, height, inset);
        let top = top.round() as i64;
        let border = scale.size(1.0);
        for (page, span) in rows.iter().enumerate() {
            let (page_width, page_height) = (span.width, span.height);
            let row_top = span.top as i64 - top;
            if row_top + page_height as i64 <= 0 || row_top >= height as i64 {
                continue;
            }
            // Страница, которой не хватило высоты, уже остальных и стоит посередине.
            let left = left + width.saturating_sub(page_width) / 2;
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
                .filter(|(drawn_width, _)| *drawn_width == width);
            let Some((_, picture)) = picture else {
                let page_edges = (left as f32, (left + page_width) as f32);
                self.out
                    .fill(page_edges, row_top as i32, page_height, 0xffffff);
                let label = match failed_pages.contains(&page) {
                    true => Phrase::PageNotDrawn(page + 1),
                    false => Phrase::Page(page + 1),
                };
                let label = label.to_string();
                let row = (page_edges, row_top as i32, page_height);
                self.write_centered((Face::Small, &label), row, 0x808080);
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
            .filter_map(|(page, span)| {
                let (y, thumb_height) = (span.top as i64 - top, span.height);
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
            width: strip_width,
            pad: padding,
            current,
            ..
        } = strip;
        self.out
            .fill((left as f32, width as f32), 0, height, background);
        let border = scale.size(1.0);
        self.out
            .fill((left as f32, (left + border) as f32), 0, height, hair_color);
        for (page, rect) in thumb_rects {
            let (thumb_top, thumb_height) = (i64::from(rect.top), rows[page].height);
            let number_left = left + padding;
            let number_edges = (number_left as f32, (number_left + strip_width) as f32);
            let thumb_width = rows[page].width;
            let thumb_left = number_left + strip_width.saturating_sub(thumb_width) / 2;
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
            let color = if page == current { text } else { dim };
            let row = (
                number_edges,
                (thumb_top + (thumb_height + gap) as i64) as i32,
                scale.line(Face::Small),
            );
            self.write_centered((Face::Small, &number), row, color);
        }
    }
}

/// Место страницы PDF среди остальных, в пикселях.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSpan {
    pub top: usize,
    pub height: usize,
    /// Меньше ширины остальных, если в полную ширину страница вышла бы слишком высокой.
    pub width: usize,
}

/// Страницы PDF для рисования.
pub struct PdfPages<'a> {
    pub page_spans: &'a [PageSpan],
    /// Нарисованные страницы: для какой ширины страниц нарисована и её картинка.
    pub page_pictures: &'a HashMap<usize, (usize, Arc<Picture>)>,
    /// Страницы, которые нарисовать не удалось.
    pub failed_pages: &'a BTreeSet<usize>,
    /// Левый край и ширина страниц.
    pub left: usize,
    pub width: usize,
    /// На сколько пикселей прокручены страницы.
    pub top: f64,
}

/// Полоса миниатюр PDF для рисования.
pub struct PdfStrip<'a> {
    pub page_spans: &'a [PageSpan],
    pub thumbs: &'a HashMap<usize, Arc<Picture>>,
    /// Левый край полосы, ширина миниатюр и отступ до них.
    pub left: usize,
    pub width: usize,
    pub pad: usize,
    /// На сколько пикселей прокручена полоса.
    pub top: f64,
    pub current: usize,
}
