//! Страницы PDF на месте текста вкладки: листы на `inset` с чертой вокруг, справа полоса
//! миниатюр с номерами.

use std::{collections::HashMap, sync::Arc};

use winit::window::CursorIcon;

use super::{Canvas, Face, Painter, Rect, Target, float::Lift, size};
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
    /// Рисует страницы `pages` на `inset` с чертой вокруг каждой. Страница без картинки нужной
    /// ширины - белый лист с номером, пока она рисуется.
    pub fn pdf(&mut self, canvas: &mut Canvas, scale: f32, pages: PdfPages) {
        let PdfPages {
            placed,
            drawn,
            left,
            width,
            top,
        } = pages;
        let theme = self.theme;
        let height = canvas.area.height;
        canvas.fill(0.0, canvas.area.width as f32, 0, height, theme.inset);
        // Страницы закрывают текст вкладки: под ними ничего не нажимается.
        let whole = Rect {
            left: 0.0,
            top: 0,
            width: canvas.area.width as f32,
            height,
        };
        self.hit(canvas, whole, Target::Nothing, CursorIcon::Default);
        let mut part = canvas.part(0, 0, canvas.area.width, height);
        let top = top.round() as i64;
        let hair = size(1.0, scale);
        for (page, &(at, tall)) in placed.iter().enumerate() {
            let y = at as i64 - top;
            if y + tall as i64 <= 0 || y >= height as i64 {
                continue;
            }
            let sheet = Rect {
                left: left as f32,
                top: y as i32,
                width: width as f32,
                height: tall,
            };
            self.shadow(&mut part, scale, sheet, Lift::Sheet);
            let ring = (left - hair) as f32;
            let outer = (ring, (left + width + hair) as f32);
            part.fill(
                outer.0,
                outer.1,
                y as i32 - hair as i32,
                tall + 2 * hair,
                theme.hair,
            );
            let picture = drawn.get(&page).filter(|(drawn, _)| *drawn == width);
            let Some((_, picture)) = picture else {
                part.fill(left as f32, (left + width) as f32, y as i32, tall, 0xffffff);
                let page_label = format!("стр. {}", page + 1);
                let text_width = self.measure(Face::Small, &page_label, scale);
                let x = left as f32 + (width as f32 - text_width) / 2.0;
                let middle = Face::Small.centered(y as i32, tall, scale);
                self.write(
                    &mut part,
                    scale,
                    Face::Small,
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

    /// Рисует полосу миниатюр `strip` до правого края области на фоне острова с чертой
    /// слева: у каждой миниатюры черта, у текущей страницы - кольцо 2 `accent`, под
    /// указателем - черта ярче; номер под миниатюрой.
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
        let height = canvas.area.height;
        let label = Face::Small.line(scale);
        let gap = size(4.0, scale);
        let right = canvas.area.width as f32;
        canvas.fill(left as f32, right, 0, height, theme.background);
        let hair = size(1.0, scale);
        canvas.fill(left as f32, (left + hair) as f32, 0, height, theme.hair);
        let mut part = canvas.part(0, 0, canvas.area.width, height);
        let x = left + pad;
        let top = top.round() as i64;
        for (page, &(at, tall)) in placed.iter().enumerate() {
            let y = at as i64 - top;
            if y + (tall + gap + label) as i64 <= 0 || y >= height as i64 {
                continue;
            }
            let place = Rect {
                left: left as f32,
                top: y as i32,
                width: right - left as f32,
                height: tall + gap + label,
            };
            self.hit(&part, place, Target::Thumb(page), CursorIcon::Pointer);
            let (ring, color) = match (page == current, self.hover == Target::Thumb(page)) {
                (true, _) => (size(2.0, scale), theme.accent),
                (false, true) => (hair, theme.dim),
                _ => (hair, theme.hair),
            };
            part.fill(
                (x - ring) as f32,
                (x + width + ring) as f32,
                y as i32 - ring as i32,
                tall + 2 * ring,
                color,
            );
            match thumbs.get(&page) {
                Some(picture) => {
                    let rows = picture.height.min(tall);
                    part.blit((&picture.pixels, picture.width), rows, x, y);
                }
                None => part.fill(x as f32, (x + width) as f32, y as i32, tall, 0xffffff),
            }
            let number = (page + 1).to_string();
            let text_width = self.measure(Face::Small, &number, scale);
            let middle = x as f32 + (width as f32 - text_width) / 2.0;
            let color = if page == current {
                theme.text
            } else {
                theme.dim
            };
            self.write(
                &mut part,
                scale,
                Face::Small,
                &number,
                (middle, (y + (tall + gap) as i64) as i32),
                color,
            );
        }
    }
}
