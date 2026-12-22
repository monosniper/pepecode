//! PDF: страницы и полоса миниатюр.

use std::collections::HashMap;
use std::sync::Arc;

use crate::{
    draw::{Face, FloatingShape, Item, Rect, parts::Painter},
    picture::Picture,
    text::Phrase,
};

impl Painter<'_> {
    /// Страницы `pages` во всё место `(width, height)` на `inset` с чертой вокруг каждой.
    /// Страница без картинки нужной ширины - белый лист с номером, пока она рисуется.
    pub fn pdf(&mut self, (width, height): (usize, usize), pages: PdfPages) {
        let PdfPages {
            placed,
            drawn,
            left,
            width: wide,
            top,
        } = pages;
        let (scale, theme) = (self.style.scale, &self.style.theme);
        let (inset, hair_color) = (theme.inset, theme.hair);
        self.out.fill((0.0, width as f32), 0, height, inset);
        let top = top.round() as i64;
        let hair = scale.size(1.0);
        for (page, &(at, tall)) in placed.iter().enumerate() {
            let y = at as i64 - top;
            if y + tall as i64 <= 0 || y >= height as i64 {
                continue;
            }
            self.out.push(Item::Shadow {
                edges: (left as f32, (left + wide) as f32),
                top: y as i32,
                height: tall,
                shape: FloatingShape::Page,
            });
            let ring = left.saturating_sub(hair) as f32;
            let outer = (ring, (left + wide + hair) as f32);
            self.out
                .fill(outer, y as i32 - hair as i32, tall + 2 * hair, hair_color);
            let picture = drawn.get(&page).filter(|(drawn, _)| *drawn == wide);
            let Some((_, picture)) = picture else {
                let sheet = (left as f32, (left + wide) as f32);
                self.out.fill(sheet, y as i32, tall, 0xffffff);
                let label = Phrase::Page(page + 1).to_string();
                let x = left as f32 + (wide as f32 - self.width(Face::Small, &label)) / 2.0;
                let middle = scale.centered(Face::Small, y as i32, tall);
                self.write(Face::Small, &label, (x, middle), 0x808080);
                continue;
            };
            self.out.push(Item::Page {
                picture: Arc::clone(picture),
                rows: picture.height.min(tall),
                at: (left, y),
            });
        }
    }

    /// Места миниатюр полосы `strip`, которые видны в месте высотой `height` шириной `width`:
    /// страница и место с номером под ней.
    pub fn thumbnail_rects(
        &self,
        (width, height): (usize, usize),
        strip: &PdfStrip,
    ) -> Vec<(usize, Rect)> {
        let scale = self.style.scale;
        let label = scale.line(Face::Small);
        let gap = scale.size(4.0);
        let top = strip.top.round() as i64;
        let left = strip.left as f32;
        (strip.placed.iter().enumerate())
            .filter_map(|(page, &(at, tall))| {
                let y = at as i64 - top;
                let hidden = y + (tall + gap + label) as i64 <= 0 || y >= height as i64;
                let place = Rect {
                    left,
                    top: y as i32,
                    width: width as f32 - left,
                    height: tall + gap + label,
                };
                (!hidden).then_some((page, place))
            })
            .collect()
    }

    /// Полоса миниатюр `strip` до правого края места `(width, height)` на фоне панели с чертой
    /// слева: у каждой миниатюры черта, у текущей страницы - кольцо 2 `accent`, под указателем
    /// (`hovered`) - черта ярче; номер под миниатюрой.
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
        let places = self.thumbnail_rects((width, height), &strip);
        let PdfStrip {
            placed,
            thumbs,
            left,
            width: wide,
            pad,
            current,
            ..
        } = strip;
        self.out
            .fill((left as f32, width as f32), 0, height, background);
        let hair = scale.size(1.0);
        self.out
            .fill((left as f32, (left + hair) as f32), 0, height, hair_color);
        let x = left + pad;
        for (page, place) in places {
            let (y, tall) = (i64::from(place.top), placed[page].1);
            let (ring, color) = match (page == current, hovered == Some(page)) {
                (true, _) => (scale.size(2.0), accent),
                (false, true) => (hair, dim),
                _ => (hair, hair_color),
            };
            let edges = ((x - ring) as f32, (x + wide + ring) as f32);
            self.out
                .fill(edges, y as i32 - ring as i32, tall + 2 * ring, color);
            match thumbs.get(&page) {
                Some(picture) => self.out.push(Item::Page {
                    picture: Arc::clone(picture),
                    rows: picture.height.min(tall),
                    at: (x, y),
                }),
                None => self
                    .out
                    .fill((x as f32, (x + wide) as f32), y as i32, tall, 0xffffff),
            }
            let number = (page + 1).to_string();
            let middle = x as f32 + (wide as f32 - self.width(Face::Small, &number)) / 2.0;
            let color = if page == current { text } else { dim };
            let at = (middle, (y + (tall + gap) as i64) as i32);
            self.write(Face::Small, &number, at, color);
        }
    }
}

/// Страницы PDF для отрисовки.
pub struct PdfPages<'a> {
    /// Верх и высота каждой страницы в пикселях.
    pub placed: &'a [(usize, usize)],
    /// Нарисованные страницы: ширина, в которую нарисована, и картинка.
    pub drawn: &'a HashMap<usize, (usize, Arc<Picture>)>,
    /// Левый край и ширина страниц.
    pub left: usize,
    pub width: usize,
    /// Прокрутка в пикселях.
    pub top: f64,
}

/// Полоса миниатюр PDF для отрисовки.
pub struct PdfStrip<'a> {
    /// Верх и высота каждой миниатюры в пикселях.
    pub placed: &'a [(usize, usize)],
    pub thumbs: &'a HashMap<usize, Arc<Picture>>,
    /// Левый край полосы, ширина миниатюр и отступ до них.
    pub left: usize,
    pub width: usize,
    pub pad: usize,
    /// Прокрутка в пикселях.
    pub top: f64,
    pub current: usize,
}
