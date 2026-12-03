//! Страницы PDF на месте текста вкладки.

use std::{collections::HashMap, sync::Arc};

use super::{Canvas, Hover, Painter, blend, chrome::label, draw, line_height, text_height};
use crate::picture::Picture;

impl Painter {
    /// Рисует страницы `placed` (верх и высота каждой, пиксели) шириной `width` от левого края
    /// `left`, прокрученные на `top` пикселей. Страница без картинки нужной ширины - белый лист
    /// с номером, пока она рисуется.
    #[allow(clippy::too_many_arguments)]
    pub fn pdf(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        placed: &[(usize, usize)],
        drawn: &HashMap<usize, (usize, Arc<Picture>)>,
        (left, width): (usize, usize),
        top: f64,
    ) {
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
                let laid = label(
                    &mut self.labels,
                    &mut self.fonts,
                    format!("стр. {}", page + 1),
                    scale,
                );
                let x = left as f32 + (width as f32 - laid.width) / 2.0;
                let middle = y as i32 + (tall / 2) as i32 - line_height(scale) as i32 / 2;
                draw(
                    &mut part,
                    &mut self.fonts,
                    &mut self.glyphs,
                    laid,
                    x,
                    middle,
                    0x808080,
                );
                continue;
            };
            let columns = picture.width.min(part.area.width.saturating_sub(left));
            for row in 0..picture.height.min(tall) {
                let line = y + row as i64;
                if line < 0 {
                    continue;
                }
                let source = &picture.pixels[row * picture.width..][..columns];
                let target = part.row(line as usize);
                if let Some(target) = target.get_mut(left..left + columns) {
                    target.copy_from_slice(source);
                }
            }
        }
    }

    /// Рисует полосу миниатюр от левого края `left` до правого края области: миниатюры
    /// `placed` шириной `width` с отступом `pad`, прокрученные на `top` пикселей; страница
    /// `current` в рамке, под указателем - подсвечена.
    #[allow(clippy::too_many_arguments)]
    pub fn pdf_strip(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        placed: &[(usize, usize)],
        thumbs: &HashMap<usize, Arc<Picture>>,
        (left, width, pad): (usize, usize, usize),
        top: f64,
        current: usize,
    ) {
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
                (false, true) => Some(blend(theme.chrome, theme.text, 90)),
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
                    let columns = picture.width.min(width);
                    for row in 0..picture.height.min(tall) {
                        let line = y + row as i64;
                        if line < 0 {
                            continue;
                        }
                        let source = &picture.pixels[row * picture.width..][..columns];
                        if let Some(target) = part.row(line as usize).get_mut(x..x + columns) {
                            target.copy_from_slice(source);
                        }
                    }
                }
                None => part.fill(x as f32, (x + width) as f32, y as i32, tall, 0xffffff),
            }
            let number = (page + 1).to_string();
            let laid = label(&mut self.labels, &mut self.fonts, number, scale);
            let middle = x as f32 + (width as f32 - laid.width) / 2.0;
            let color = if page == current {
                theme.text
            } else {
                theme.dim
            };
            draw(
                &mut part,
                &mut self.fonts,
                &mut self.glyphs,
                laid,
                middle,
                (y + tall as i64) as i32 + 2,
                color,
            );
        }
    }
}
