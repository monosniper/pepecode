//! Страницы PDF на месте текста вкладки.

use std::{collections::HashMap, sync::Arc};

use super::{Canvas, Face, Hover, Painter, line_height, text_height};
use crate::picture::Picture;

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

impl Painter {
    /// Рисует страницы `pages`. Страница без картинки нужной ширины - белый лист с номером,
    /// пока она рисуется.
    pub fn pdf(&mut self, canvas: &mut Canvas, scale: f32, pages: PdfPages) {
        let PdfPages {
            placed,
            drawn,
            left,
            width,
            top,
        } = pages;
        let theme = self.theme;
        let height = text_height(canvas.area.height, scale);
        canvas.fill(0.0, canvas.area.width as f32, 0, height, theme.background);
        let mut part = canvas.part(0, 0, canvas.area.width, height);
        let top = top.round() as i64;
        for (page, &(at, tall)) in placed.iter().enumerate() {
            let y = at as i64 - top;
            if y + tall as i64 <= 0 || y >= height as i64 {
                continue;
            }
            let picture = drawn.get(&page).filter(|(drawn, _)| *drawn == width);
            let Some((_, picture)) = picture else {
                part.fill(left as f32, (left + width) as f32, y as i32, tall, 0xffffff);
                let page_label = format!("стр. {}", page + 1);
                let text_width = self.measure(Face::Code, &page_label, scale);
                let x = left as f32 + (width as f32 - text_width) / 2.0;
                let middle = y as i32 + (tall / 2) as i32 - line_height(scale) as i32 / 2;
                self.write(
                    &mut part,
                    scale,
                    Face::Code,
                    &page_label,
                    (x, middle),
                    0x808080,
                );
                continue;
            };
            let rows = picture.height.min(tall);
            part.blit((&picture.pixels, picture.width), rows, left, y);
        }
    }

    /// Рисует полосу миниатюр `strip` до правого края области: текущая страница в рамке,
    /// под указателем - подсвечена.
    pub fn pdf_strip(&mut self, canvas: &mut Canvas, scale: f32, strip: PdfStrip) {
        let PdfStrip {
            placed,
            thumbs,
            left,
            width,
            pad,
            top,
            current,
        } = strip;
        let theme = self.theme;
        let height = text_height(canvas.area.height, scale);
        let line = line_height(scale);
        let right = canvas.area.width as f32;
        canvas.fill(left as f32, right, 0, height, theme.chrome);
        canvas.fill(
            left as f32,
            left as f32 + scale.max(1.0),
            0,
            height,
            theme.shown,
        );
        let mut part = canvas.part(0, 0, canvas.area.width, height);
        let x = left + pad;
        let top = top.round() as i64;
        for (page, &(at, tall)) in placed.iter().enumerate() {
            let y = at as i64 - top;
            if y + (tall + line) as i64 <= 0 || y >= height as i64 {
                continue;
            }
            // Рамка текущей страницы и подсветка под указателем.
            let frame = match (page == current, self.hover == Hover::Thumb(page)) {
                (true, _) => Some(theme.cursor),
                (false, true) => Some(theme.active),
                _ => None,
            };
            if let Some(color) = frame {
                let border = (2.0 * scale).max(1.0);
                part.fill(
                    x as f32 - border,
                    (x + width) as f32 + border,
                    y as i32 - border as i32,
                    tall + 2 * border as usize,
                    color,
                );
            }
            match thumbs.get(&page) {
                Some(picture) => {
                    let rows = picture.height.min(tall);
                    part.blit((&picture.pixels, picture.width), rows, x, y);
                }
                None => part.fill(x as f32, (x + width) as f32, y as i32, tall, 0xffffff),
            }
            let number = (page + 1).to_string();
            let text_width = self.measure(Face::Code, &number, scale);
            let middle = x as f32 + (width as f32 - text_width) / 2.0;
            let color = if page == current {
                theme.text
            } else {
                theme.dim
            };
            self.write(
                &mut part,
                scale,
                Face::Code,
                &number,
                (middle, (y + tall as i64) as i32 + 2),
                color,
            );
        }
    }
}
