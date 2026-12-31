//! Разбирает PDF, рисует его страницы библиотекой hayro и считает, где они стоят во вкладке.

use std::{path::Path, sync::Arc};

use hayro::{
    PixmapSettings, RenderCache, RenderSettings,
    hayro_syntax::{LoadPdfError, Pdf},
    vello_cpu::color::palette::css::WHITE,
};
use pepe_ui::draw::{PixelRect, UiStyle, parts::PageSpan};

use crate::{infra::failure::Failure, text::UiText, viewers::picture::Picture};

/// Наибольшая сторона нарисованной страницы: hayro рисует в холст со сторонами до 65535.
const MAX_SIDE: f32 = 16_384.0;

pub fn is_pdf(path: &Path) -> bool {
    (path.extension()).is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

/// Почему документ не открылся.
fn load_error(error: &LoadPdfError) -> UiText {
    match error {
        LoadPdfError::Decryption(_) => UiText::PdfEncrypted,
        LoadPdfError::Invalid => UiText::PdfNotParsed,
    }
}

/// Документ файла `path` и размеры его страниц в пунктах.
pub fn parse(path: &Path) -> Result<(Pdf, Vec<(f32, f32)>), Failure> {
    let bytes = crate::infra::util::read_regular(path, crate::infra::util::MAX_FILE_SIZE)?;
    // Паника на кривом файле не должна завершить поток открытия: вкладка появится с ошибкой.
    let (pdf, pages) = crate::infra::panics::guarded(UiText::PdfNotParsed, || {
        let pdf = Pdf::new(bytes).map_err(|error| {
            log!("PDF {}: {error:?}", path.display());

            load_error(&error)
        })?;
        let pages = (pdf.pages().iter())
            .map(|page| page.render_dimensions())
            .collect::<Vec<_>>();

        Ok((pdf, pages))
    })?;
    if pages.is_empty() {
        return Err(UiText::PdfNoPages.into());
    }

    Ok((pdf, pages))
}

/// Масштаб страницы размером `width` на `height` пунктов во вкладке, где страницам отведено
/// `available_width` пикселей: слишком высокая страница рисуется уже.
fn page_scale((width, height): (f32, f32), available_width: usize) -> f32 {
    (available_width as f32 / width.max(1.0))
        .min(MAX_SIDE / height.max(1.0))
        .min(MAX_SIDE / width.max(1.0))
}

/// Рисует страницу `page` для ширины `width` пикселей; `None` - страницы нет или hayro на ней упал.
pub fn draw<'a>(
    pdf: &'a Pdf,
    cache: &RenderCache<'a>,
    page: usize,
    width: usize,
) -> Option<Picture> {
    let pdf_page = pdf.pages().get(page)?;
    let scale = page_scale(pdf_page.render_dimensions(), width);
    let pixmap_settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };
    // На кривом файле hayro может запаниковать, тогда страница просто не появится.
    let pixmap = crate::infra::panics::catch(|| {
        let render_settings = RenderSettings::default();
        hayro::render(
            pdf_page,
            cache,
            &Default::default(),
            &render_settings,
            &pixmap_settings,
        )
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

/// Разобранный документ. Копии делят одну память.
#[derive(Clone)]
pub struct Document(Arc<Pdf>);

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Document").finish_non_exhaustive()
    }
}

/// Документы равны, если это одна и та же память; содержимое не сравнивается.
impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Document {
    /// Документ файла `path` и размеры его страниц в пунктах.
    pub fn open(path: &Path) -> Result<(Document, Vec<(f32, f32)>), Failure> {
        let (pdf, pages) = parse(path)?;

        Ok((Document(Arc::new(pdf)), pages))
    }

    /// Рисует страницу `page`, как `draw`.
    pub fn page(&self, page: usize, width: usize) -> Option<Picture> {
        draw(&self.0, &RenderCache::new(), page, width)
    }
}

/// Место каждой страницы, если им отведено `width` пикселей в ширину и стоят они одна под другой с
/// промежутком `gap`.
pub fn layout(pages: &[(f32, f32)], width: usize, gap: usize) -> Vec<PageSpan> {
    let mut top = gap;
    (pages.iter())
        .map(|&(page_width, page_height)| {
            let scale = page_scale((page_width, page_height), width);
            let span = PageSpan {
                top,
                height: (page_height * scale).round() as usize,
                width: (page_width.max(1.0) * scale).round() as usize,
            };
            top += span.height + gap;

            span
        })
        .collect()
}

/// Наименьшая ширина страниц, при которой рядом с ними есть полоса миниатюр, в пикселях.
const NARROWEST: f32 = 100.0;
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
/// На сколько строк прокручивает нажатие стрелки.
pub const ARROW: f64 = 3.0;

/// Раскладка PDF в области вкладки `rect` в стиле `style` при ширине символа кода `cell_width`.
pub fn pdf_frame(rect: PixelRect, style: &UiStyle, cell_width: f32) -> PdfLayout {
    let scale = style.scale.ui;
    let (thumb, thumbnails_width) = (
        (THUMB * scale) as usize,
        (THUMBNAILS_WIDTH * scale) as usize,
    );
    let pad = thumbnails_width.saturating_sub(thumb) / 2;
    let margins = 4.0 * cell_width;
    // В узкой панели полоса закрыла бы страницы, и её нет.
    let has_strip = rect.width as f32 >= thumbnails_width as f32 + NARROWEST + margins;
    let strip = rect.width - if has_strip { thumbnails_width } else { 0 };
    let width = (strip as f32 - margins).clamp(1.0, WIDEST) as usize;

    PdfLayout {
        left: strip.saturating_sub(width) / 2,
        width,
        gap: (PAGE_GAP * scale) as usize,
        thumb_gap: (THUMB_GAP * scale) as usize,
        view: rect.height,
        line: style.line(),
        has_strip,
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
pub fn part_at(x: f64, layout: PdfLayout) -> PdfPart {
    match x >= layout.strip as f64 {
        true => PdfPart::Strip,
        false => PdfPart::Pages,
    }
}

/// Раскладка вкладки PDF в пикселях. `left`, `width` и `gap` - левый край, ширина страниц и
/// промежуток между ними, `view` - высота видимой части, `line` - высота строки, `strip` - левый
/// край полосы миниатюр справа, а без неё (`has_strip`) - правый край вкладки, `thumb` - ширина
/// миниатюры.
#[derive(Clone, Copy)]
pub struct PdfLayout {
    pub left: usize,
    pub width: usize,
    pub gap: usize,
    pub view: usize,
    pub line: usize,
    pub has_strip: bool,
    pub strip: usize,
    pub thumb: usize,
    /// Отступ миниатюр от левого края полосы; они стоят посередине неё.
    pub pad: usize,
    /// Промежуток под номером миниатюры.
    pub thumb_gap: usize,
}

impl PdfLayout {
    /// Промежуток между миниатюрами вместе с номером страницы под каждой.
    pub fn thumb_gap(&self) -> usize {
        self.line + self.thumb_gap
    }
}

/// Номера страниц, которые видны в окне высотой `height` при прокрутке на `top` пикселей; `pages` -
/// место каждой.
pub fn visible(pages: &[PageSpan], top: f64, height: usize) -> std::ops::Range<usize> {
    let bottom = top + height as f64;
    let first = pages
        .iter()
        .position(|page| (page.top + page.height) as f64 > top);
    let Some(first) = first else {
        return 0..0;
    };
    let last = pages[first..]
        .iter()
        .position(|page| page.top as f64 >= bottom)
        .map_or(pages.len(), |offset| first + offset);

    first..last
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Место страницы шириной 50.
    fn span(top: usize, height: usize) -> PageSpan {
        PageSpan {
            top,
            height,
            width: 50,
        }
    }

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
        let mut document = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(document.len());
            document += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
        }
        let table_offset = document.len();
        document += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        for offset in offsets {
            document += &format!("{offset:010} 00000 n \n");
        }
        document += &format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table_offset}\n%%EOF\n",
            objects.len() + 1
        );
        let pdf = Pdf::new(document.into_bytes()).unwrap();
        let cache = RenderCache::new();
        let picture = draw(&pdf, &cache, 0, 200).unwrap();
        assert_eq!((picture.width, picture.height), (200, 100));
        // Верх справа - белый, низ слева - чёрный.
        assert_eq!(picture.pixels[150], 0xffffff);
        assert_eq!(picture.pixels[99 * 200 + 5], 0);
        assert!(draw(&pdf, &cache, 1, 200).is_none());
    }

    #[test]
    fn broken_file_is_explained_in_words() {
        let root = crate::infra::util::TempDir::new("pdf-broken");
        let file = root.join("a.pdf");
        std::fs::write(&file, "не PDF").unwrap();
        let error = parse(&file).err().unwrap();
        assert_eq!(error, UiText::PdfNotParsed.into());
    }

    #[test]
    fn line_of_the_layout_follows_the_code_size() {
        let line = |code| {
            let mut style = pepe_ui::draw::DEFAULT_STYLE.clone();
            style.scale.code = code;
            let rect = PixelRect {
                width: 800,
                height: 600,
                ..PixelRect::default()
            };

            pdf_frame(rect, &style, 8.0).line
        };
        assert_eq!(line(2.0), 2 * line(1.0));
    }

    #[test]
    fn pages_stack_with_gaps_at_the_given_width() {
        let pages = [(100.0, 200.0), (200.0, 100.0)];
        assert_eq!(layout(&pages, 50, 10), [span(10, 100), span(120, 25)]);
    }

    /// Картинка страницы не выше `MAX_SIDE`: место у неё того же размера, иначе часть его осталась бы
    /// пустой.
    #[test]
    fn page_drawn_smaller_gets_a_smaller_place() {
        let page = (100.0, 20_000.0);
        let place = layout(&[page], 1000, 0)[0];
        assert_eq!(place.height as f32, MAX_SIDE);
        assert_eq!(place.width, 82);
    }

    /// Место в панели шириной `width`.
    fn frame(width: usize) -> PdfLayout {
        let rect = PixelRect {
            width,
            height: 600,
            ..PixelRect::default()
        };

        pdf_frame(rect, &pepe_ui::draw::DEFAULT_STYLE, 8.0)
    }

    #[test]
    fn strip_never_covers_the_pages() {
        let mut has_strips = Vec::new();
        for width in 100..1_000 {
            let frame = frame(width);
            assert!(frame.left + frame.width <= frame.strip, "{width}");
            assert!(frame.width >= NARROWEST as usize || !frame.has_strip);
            has_strips.push(frame.has_strip);
        }
        assert!(has_strips.is_sorted() && has_strips.contains(&true));
        assert!(!has_strips[0]);
    }

    #[test]
    fn wheel_scrolls_the_part_under_pointer() {
        let layout = PdfLayout {
            left: 0,
            width: 500,
            gap: 8,
            view: 600,
            line: 20,
            has_strip: true,
            strip: 700,
            thumb: 100,
            pad: 10,
            thumb_gap: 4,
        };
        assert_eq!(part_at(699.0, layout), PdfPart::Pages);
        assert_eq!(part_at(700.0, layout), PdfPart::Strip);
    }

    #[test]
    fn only_pages_in_the_window_are_visible() {
        let pages = [span(10, 100), span(120, 100), span(230, 100)];
        assert_eq!(visible(&pages, 0.0, 50), 0..1);
        assert_eq!(visible(&pages, 115.0, 50), 1..2);
        assert_eq!(visible(&pages, 100.0, 200), 0..3);
        assert_eq!(visible(&pages, 400.0, 50), 0..0);
    }
}
