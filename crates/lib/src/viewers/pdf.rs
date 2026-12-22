//! PDF: разбор документа и отрисовка его страниц hayro.

use std::{path::Path, sync::Arc};

use hayro::{
    PixmapSettings, RenderCache, RenderSettings, hayro_syntax::Pdf,
    vello_cpu::color::palette::css::WHITE,
};
use pepe_ui::draw::PixelRect;

use crate::text::{Phrase, UiText, t};
use crate::viewers::picture::Picture;

/// Наибольшая сторона нарисованной страницы: hayro рисует в холст со сторонами до 65535.
const MAX_SIDE: f32 = 16_384.0;

pub fn is_pdf(path: &Path) -> bool {
    (path.extension()).is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// Документ файла `path` и размеры его страниц; кривой файл - текст ошибки.
pub fn parse(path: &Path) -> Result<(Pdf, Vec<(f32, f32)>), String> {
    let bytes = crate::infra::util::read_regular(path, crate::infra::util::MAX_FILE_SIZE)
        .map_err(|error| error.to_string())?;
    // Паника на кривом файле не завершает поток открытия: вкладка появляется с ошибкой.
    let (pdf, pages) = crate::infra::panics::guarded(t(UiText::PdfNotParsed), || {
        let pdf =
            Pdf::new(bytes).map_err(|error| Phrase::PdfNotParsedBecause(&error).to_string())?;
        let pages = (pdf.pages().iter())
            .map(|page| page.render_dimensions())
            .collect::<Vec<_>>();

        Ok((pdf, pages))
    })?;
    if pages.is_empty() {
        return Err(t(UiText::PdfNoPages).into());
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
    // Паника на кривом файле перехватывается: страница просто не появится.
    let pixmap = crate::infra::panics::catch(|| {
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

/// Разобранный документ: копия - та же память; страницы рисует `page`.
#[derive(Clone)]
pub struct Document(Arc<Pdf>);

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Document").finish_non_exhaustive()
    }
}

/// Тот же документ - та же память, а не то же содержимое.
impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Document {
    /// Документ файла `path` и размеры его страниц в пунктах; кривой файл - текст ошибки.
    pub fn open(path: &Path) -> Result<(Document, Vec<(f32, f32)>), String> {
        let (pdf, pages) = parse(path)?;

        Ok((Document(Arc::new(pdf)), pages))
    }

    /// Страница `page` шириной `width` пикселей; `None` - страницы нет или hayro на ней упал.
    pub fn page(&self, page: usize, width: usize) -> Option<Picture> {
        draw(&self.0, &RenderCache::new(), page, width)
    }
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

/// Наибольшая ширина страницы на экране, в пикселях.
pub const WIDEST: f32 = 1400.0;
/// Сколько страниц вокруг видимых остаются нарисованными.
pub const KEPT_PAGES_AROUND: usize = 2;
/// Ширина миниатюры и полосы миниатюр при масштабе 1, в пикселях (`pdf-th`, `pdf-thumbs`).
pub const THUMB: f32 = 92.0;
pub const THUMBNAILS_WIDTH: f32 = 172.0;
/// Промежуток между страницами (`space-4`) и под номером миниатюры (`space-3`).
pub const PAGE_GAP: f32 = 16.0;
pub const THUMB_GAP: f32 = 16.0;
/// Сколько миниатюр вокруг видимых в полосе остаются нарисованными.
pub const THUMBS_AROUND: usize = 10;
/// Строк прокрутки на нажатие стрелки.
pub const ARROW: f64 = 3.0;

/// Рамка PDF в области вкладки `rect` при масштабе `scale` и ширине символа кода `cell`.
pub fn pdf_frame(rect: PixelRect, scale: f32, cell: f32) -> PdfLayout {
    let line = pepe_ui::draw::line_height(scale);
    let (thumb, column) = (
        (THUMB * scale) as usize,
        (THUMBNAILS_WIDTH * scale) as usize,
    );
    let pad = column.saturating_sub(thumb) / 2;
    let strip = rect.width.saturating_sub(column);
    let width = (strip as f32 - 4.0 * cell).clamp(100.0, WIDEST) as usize;

    PdfLayout {
        left: strip.saturating_sub(width) / 2,
        width,
        gap: (PAGE_GAP * scale) as usize,
        thumb_gap: (THUMB_GAP * scale) as usize,
        view: rect.height,
        line,
        strip,
        thumb,
        pad,
    }
}

/// Листаемая часть вкладки PDF.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PdfPart {
    Pages,
    /// Полоса миниатюр справа.
    Strip,
}

/// Часть PDF в точке окна с левым краем `x`.
pub fn part_at(x: f64, frame: PdfLayout) -> PdfPart {
    match x >= frame.strip as f64 {
        true => PdfPart::Strip,
        false => PdfPart::Pages,
    }
}

/// Где стоят страницы: левый край и ширина страниц, промежуток, высота видимой части и
/// строки; полоса миниатюр справа - её левый край, ширина миниатюр и отступ. В пикселях.
#[derive(Clone, Copy)]
pub struct PdfLayout {
    pub left: usize,
    pub width: usize,
    pub gap: usize,
    pub view: usize,
    pub line: usize,
    pub strip: usize,
    pub thumb: usize,
    /// Отступ миниатюр от левого края полосы: они стоят посередине.
    pub pad: usize,
    /// Промежуток под номером миниатюры.
    pub thumb_gap: usize,
}

impl PdfLayout {
    /// Промежуток между миниатюрами: под каждой - номер страницы.
    pub fn thumb_gap(&self) -> usize {
        self.line + self.thumb_gap
    }
}

/// Страницы, которые видны в окне высотой `height` при прокрутке на `top` пикселей.
pub fn visible(placed: &[(usize, usize)], top: f64, height: usize) -> std::ops::Range<usize> {
    let bottom = top + height as f64;
    let first = placed
        .iter()
        .position(|&(at, tall)| (at + tall) as f64 > top);
    let Some(first) = first else {
        return 0..0;
    };
    let last = placed[first..]
        .iter()
        .position(|&(at, _)| at as f64 >= bottom)
        .map_or(placed.len(), |shift| first + shift);

    first..last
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

    #[test]
    fn wheel_scrolls_the_part_under_pointer() {
        let frame = PdfLayout {
            left: 0,
            width: 500,
            gap: 8,
            view: 600,
            line: 20,
            strip: 700,
            thumb: 100,
            pad: 10,
            thumb_gap: 4,
        };
        assert_eq!(part_at(699.0, frame), PdfPart::Pages);
        assert_eq!(part_at(700.0, frame), PdfPart::Strip);
    }

    #[test]
    fn only_pages_in_the_window_are_visible() {
        let placed = [(10, 100), (120, 100), (230, 100)];
        assert_eq!(visible(&placed, 0.0, 50), 0..1);
        assert_eq!(visible(&placed, 115.0, 50), 1..2);
        assert_eq!(visible(&placed, 100.0, 200), 0..3);
        assert_eq!(visible(&placed, 400.0, 50), 0..0);
    }
}
