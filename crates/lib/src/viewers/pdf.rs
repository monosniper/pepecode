//! PDF: разбор документа и отрисовка его страниц hayro.

use std::path::Path;

use hayro::{
    PixmapSettings, RenderCache, RenderSettings, hayro_syntax::Pdf,
    vello_cpu::color::palette::css::WHITE,
};

use crate::text::{Phrase, Text, t};
use crate::viewers::picture::Picture;

/// Наибольшая сторона нарисованной страницы: hayro рисует в холст со сторонами до 65535.
const MAX_SIDE: f32 = 16_384.0;

pub fn is_pdf(path: &Path) -> bool {
    (path.extension()).is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// Документ файла `path` и размеры его страниц; кривой файл - текст ошибки.
pub fn parse(path: &Path) -> Result<(Pdf, Vec<(f32, f32)>), String> {
    let bytes = crate::infra::util::read_regular(path, crate::infra::util::WHOLE)
        .map_err(|error| error.to_string())?;
    // Кривой файл не роняет поток открытия: вкладка появляется с ошибкой.
    let (pdf, pages) = crate::infra::guard::guarded(t(Text::PdfNotParsed), || {
        let pdf =
            Pdf::new(bytes).map_err(|error| Phrase::PdfNotParsedBecause(&error).to_string())?;
        let pages = (pdf.pages().iter())
            .map(|page| page.render_dimensions())
            .collect::<Vec<_>>();

        Ok((pdf, pages))
    })?;
    if pages.is_empty() {
        return Err(t(Text::PdfNoPages).into());
    }

    Ok((pdf, pages))
}

/// Страница `page` шириной `width` пикселей; `None` - страницы нет или hayro на ней упал.
pub fn draw<'a>(
    pdf: &'a Pdf,
    cache: &RenderCache<'a>,
    page: usize,
    width: usize,
) -> Option<Picture> {
    let source = pdf.pages().get(page)?;
    let (points, tall) = source.render_dimensions();
    let scale = (width as f32 / points)
        .min(MAX_SIDE / tall.max(1.0))
        .min(MAX_SIDE / points);
    let settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };
    // Кривой файл не роняет редактор: страница просто не появится.
    let pixmap = crate::infra::guard::catch(|| {
        let render = RenderSettings::default();
        hayro::render(source, cache, &Default::default(), &render, &settings)
    })?;
    let pixels = (pixmap.data_as_u8_slice().as_chunks::<4>().0.iter())
        .map(|&[red, green, blue, _]| u32::from_be_bytes([0, red, green, blue]))
        .collect();

    Some(Picture {
        width: pixmap.width() as usize,
        height: pixmap.height() as usize,
        pixels,
        frames: Vec::new(),
    })
}

/// Расположение страниц шириной `width` пикселей с промежутком `gap`: верх и высота каждой.
pub fn layout(pages: &[(f32, f32)], width: usize, gap: usize) -> Vec<(usize, usize)> {
    let mut top = gap;
    (pages.iter())
        .map(|&(points, tall)| {
            let height = (width as f32 * tall / points.max(1.0)).round() as usize;
            let placed = (top, height);
            top += height + gap;
            placed
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_is_drawn_white_with_a_black_box() {
        // Страница 100x50 пунктов с чёрным прямоугольником в левом нижнем углу.
        let content = "0 0 0 rg 0 0 20 20 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] /Contents 4 0 R >>".to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
        ];
        let mut file = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(file.len());
            file += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
        }
        let table = file.len();
        file += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        for offset in offsets {
            file += &format!("{offset:010} 00000 n \n");
        }
        file += &format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
            objects.len() + 1
        );
        let pdf = Pdf::new(file.into_bytes()).unwrap();
        let cache = RenderCache::new();
        let picture = draw(&pdf, &cache, 0, 200).unwrap();
        assert_eq!((picture.width, picture.height), (200, 100));
        // Верх справа - белый, низ слева - чёрный.
        assert_eq!(picture.pixels[150], 0xffffff);
        assert_eq!(picture.pixels[99 * 200 + 5], 0);
        assert!(draw(&pdf, &cache, 1, 200).is_none());
    }

    #[test]
    fn pages_stack_with_gaps_at_the_given_width() {
        let pages = [(100.0, 200.0), (200.0, 100.0)];
        assert_eq!(layout(&pages, 50, 10), [(10, 100), (120, 25)]);
    }
}
