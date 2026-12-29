//! Значки интерфейса и типов файлов: выбирает значок и цвет по имени файла (`file_icon`,
//! `file_look`), рисует значки со сглаживанием и хранит их растры в кэше. Сами значки - в `set`, а
//! чей какой, говорят описания языков и `assets/file_icons.toml`: таблицы из них собирает `build.rs`.

mod set;

pub use set::Icon;

use std::collections::HashMap;

use zeno::{Cap, Join, Mask, Stroke, Transform};

use crate::{
    draw::canvas::{Canvas, blend},
    theme::FileKind,
};

/// Часть рисунка: путь SVG в сетке значка, обведённый линией или залитый.
pub(crate) enum IconPath {
    Line(&'static str),
    Fill(&'static str),
}

/// Размер сетки значка: 12 - бейджи, пилюли и флажки; 16 - строки, кнопки, меню и заголовок; 20 -
/// пустые состояния и крупные значки просмотра.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    S12,
    S16,
    S20,
}

impl Size {
    /// Сторона при масштабе 1, сторона сетки рисунка и толщина линии при масштабе 1.
    const fn spec(self) -> (f32, f32, f32) {
        match self {
            Self::S12 => (12.0, 12.0, 1.0),
            Self::S16 => (16.0, 16.0, 1.0),
            Self::S20 => (20.0, 16.0, 1.35),
        }
    }

    /// Сторона значка в пикселях.
    pub(crate) fn side(self, scale: f32) -> usize {
        crate::draw::geom::scaled(self.spec().0, scale)
    }

    /// Сторона значка в пикселях как ширина: для раскладки рядом с текстом.
    pub(crate) fn width(self, scale: f32) -> f32 {
        self.side(scale) as f32
    }

    /// Верх значка, стоящего посередине полосы с верхом `top` и высотой `height`.
    pub(crate) fn top(self, top: i32, height: usize, scale: f32) -> i32 {
        top + (height as i32 - self.side(scale) as i32) / 2
    }
}

/// Растры значков при одном масштабе: степень покрытия каждого пикселя, по строкам квадрата со
/// стороной значка.
#[derive(Default)]
pub(crate) struct IconCache {
    scale: f32,
    rasters: HashMap<(Icon, Size), Vec<u8>>,
}

impl IconCache {
    /// Растр значка `icon` размера сетки `size` при масштабе `scale`. Если масштаб сменился, кэш
    /// сбрасывается.
    pub(crate) fn get(&mut self, icon: Icon, size: Size, scale: f32) -> &[u8] {
        if self.scale != scale {
            *self = Self {
                scale,
                rasters: HashMap::new(),
            };
        }

        (self.rasters.entry((icon, size))).or_insert_with(|| raster(icon, size, scale))
    }
}

impl IconCache {
    /// Рисует значок `icon` размера сетки `size` цветом `color` от точки (`left`, `top`). Левый
    /// край округляется до пикселя, потому что линии значка стоят на сетке.
    pub(crate) fn draw(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        icon: Icon,
        size: Size,
        (left, top): (f32, i32),
        color: u32,
    ) {
        let side = size.side(scale);
        #[cfg(any(test, feature = "drawn"))]
        {
            let (x, y) = (left.round(), top as f32);
            let bounds = (x, y, x + side as f32, y + side as f32);
            crate::draw::draw_log::log_drawn(
                crate::draw::draw_log::Kind::Icon(icon),
                canvas.rect,
                bounds,
                color,
            );
        }
        let raster = self.get(icon, size, scale);
        let left = left.round() as i32;
        let columns = canvas.columns(left.max(0) as usize..(left + side as i32).max(0) as usize);
        if columns.is_empty() {
            return;
        }
        let first_column = (columns.start as i32 - left) as usize;
        for y in canvas.rows(top..top + side as i32) {
            let row_coverage = &raster[(y as i32 - top) as usize * side..][..side];
            let pixels = canvas.row(y, columns.clone());
            for (pixel, &coverage) in pixels.iter_mut().zip(&row_coverage[first_column..]) {
                *pixel = blend(*pixel, color, coverage as u32);
            }
        }
    }
}

/// Рисует растр значка: каждая часть сглаживается, и части складываются как слои одного цвета.
fn raster(icon: Icon, size: Size, scale: f32) -> Vec<u8> {
    let (_, grid, width) = size.spec();
    let side = size.side(scale);
    let grid_scale = side as f32 / grid;
    let mut alpha = vec![0u8; side * side];
    let mut layer = vec![0u8; side * side];
    for part in icon.art(size) {
        layer.fill(0);
        let mut stroke = Stroke::new(width * scale);
        stroke.cap(Cap::Butt).join(Join::Miter).scale(false);
        let (path, is_line) = match *part {
            IconPath::Line(path) => (path, true),
            IconPath::Fill(path) => (path, false),
        };
        let mut mask = Mask::new(path);
        if is_line {
            mask.style(stroke);
        }
        mask.transform(Some(Transform::scale(grid_scale, grid_scale)))
            .size(side as u32, side as u32)
            .render_into(&mut layer, None);
        for (total, &layer_alpha) in alpha.iter_mut().zip(&layer) {
            let (a, b) = (*total as u32, layer_alpha as u32);
            *total = (a + b - a * b / 255) as u8;
        }
    }

    alpha
}

/// Имя, его начало или расширение, значок и тип файла, который задаёт цвет.
type Entry = (&'static str, Icon, Option<FileKind>);

include!(concat!(env!("OUT_DIR"), "/file_icons.rs"));

pub fn file_icon(name: &str) -> Icon {
    file_look(name).0
}

/// Значок языка, описание которого лежит в директории `name`; у языка без своего значка - текст.
pub fn language_icon(name: &str) -> Icon {
    let icon = BY_LANGUAGE.iter().find(|(language, _)| *language == name);

    icon.map_or(Icon::FileText, |&(_, icon)| icon)
}

/// Значок файла с именем `name` и тип, по которому выбирается цвет значка. Без типа значок цвета
/// третичного текста.
pub(crate) fn file_look(name: &str) -> (Icon, Option<FileKind>) {
    entry(name).map_or((Icon::File, None), |&(_, icon, kind)| (icon, kind))
}

/// Запись для файла с именем `name`; регистр букв не важен.
fn entry(name: &str) -> Option<&'static Entry> {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    let with = |entries: &'static [Entry], text: &str| {
        (entries.iter()).find(|(listed, ..)| listed.eq_ignore_ascii_case(text))
    };
    let by_prefix = || {
        BY_PREFIX.iter().find(|(prefix, ..)| {
            let start = name.get(..prefix.len());

            start.is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        })
    };

    with(BY_NAME, name)
        .or_else(by_prefix)
        .or_else(|| with(BY_EXTENSION, extension))
}

/// Сторона фона под значком: им отмечены надпись посреди просмотра и карточка архива.
pub(crate) const BADGE: f32 = 36.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_picked_by_the_name_then_by_the_extension() {
        assert_eq!(file_icon("main.rs"), Icon::LogoRust);
        assert_eq!(file_icon("INDEX.PHP"), Icon::LogoPhp);
        assert_eq!(file_icon("x.tsx"), Icon::LogoReact);
        assert_eq!(file_icon("LICENSE"), Icon::LogoLicense);
        assert_eq!(file_icon("Makefile"), Icon::Terminal);
        assert_eq!(file_icon("archive.tar.gz"), Icon::Archive);
        assert_eq!(file_icon("logo.PNG"), Icon::Image);
        assert_eq!(file_icon("x.jsx"), Icon::LogoReact);
        assert_eq!(file_icon("logo.svg"), Icon::LogoSvg);
        assert_eq!(file_icon("Cargo.lock"), Icon::Lock);
        assert_eq!(file_icon(".gitignore"), Icon::LogoGit);
        assert_eq!(file_icon("README"), Icon::File);
        assert_eq!(file_icon(".env"), Icon::Sliders);
        assert_eq!(file_icon("Dockerfile.dev"), file_icon("dockerfile"));
        assert_eq!(file_icon("dockerfile-notes.md"), file_icon("a.md"));
        let file_kind = |name| file_look(name).1;
        assert_eq!(file_kind("a.PHP"), Some(FileKind::Php));
        assert_eq!(file_kind("x.tsx"), Some(FileKind::Script));
        assert_eq!(file_kind("x.jsx"), Some(FileKind::Script));
        assert_eq!(file_kind("logo.svg"), Some(FileKind::Image));
        assert_eq!(file_kind("a.xml"), Some(FileKind::Markup));
        assert_eq!(file_kind("pack.tar.gz"), Some(FileKind::Archive));
        assert_eq!(file_kind("README"), None);
    }

    #[test]
    fn every_icon_rasterizes_to_its_side_at_every_scale() {
        let mut icon_cache = IconCache::default();
        for scale in [1.0, 1.25, 2.0] {
            for icon in Icon::ALL {
                for size in [Size::S12, Size::S16, Size::S20] {
                    let side = size.side(scale);
                    let raster = icon_cache.get(icon, size, scale);
                    assert_eq!(raster.len(), side * side, "{icon:?} {size:?} {scale}");
                    assert!(
                        raster.iter().any(|&coverage| coverage > 128),
                        "{icon:?} {size:?} {scale}"
                    );
                }
            }
        }
    }

    #[test]
    fn line_of_the_16_master_is_one_crisp_pixel_at_scale_1_and_two_at_2() {
        let mut icon_cache = IconCache::default();
        // Минус - это линия по y = 8.5 от x = 3.5 до 13.5.
        let raster = icon_cache.get(Icon::Minus, Size::S16, 1.0).to_vec();
        let column = |raster: &[u8], side: usize, x: usize| -> Vec<u8> {
            (0..side).map(|y| raster[y * side + x]).collect()
        };
        let painted_count =
            |column: Vec<u8>| column.iter().filter(|&&coverage| coverage > 0).count();
        assert_eq!(column(&raster, 16, 8)[8], 255);
        assert_eq!(painted_count(column(&raster, 16, 8)), 1);
        let raster = icon_cache.get(Icon::Minus, Size::S16, 2.0).to_vec();
        assert_eq!(painted_count(column(&raster, 32, 16)), 2);
        assert_eq!(column(&raster, 32, 16)[17], 255);
    }

    #[test]
    fn icon_is_tinted_by_its_coverage_and_clipped_by_the_canvas() {
        let mut icon_cache = IconCache::default();
        let (width, height) = (20, 20);
        let mut pixels = vec![0x10_10_10; width * height];
        let mut canvas = crate::draw::canvas::tests::whole_canvas(&mut pixels, width);
        let red = 0xff_00_00;
        icon_cache.draw(&mut canvas, 1.0, Icon::Minus, Size::S16, (2.4, 1), red);
        // Линия y = 8.5 от x = 3.5 до 13.5 приходится на строку 9 холста и целиком покрывает
        // столбцы 2 + 4..13.
        assert_eq!(pixels[9 * width + 10], red);
        assert_eq!(pixels[8 * width + 10], 0x10_10_10);
        assert_eq!(pixels[9 * width + 4], 0x10_10_10);
        // Значок за краем холста рисуется своей видимой частью.
        let mut canvas = crate::draw::canvas::tests::whole_canvas(&mut pixels, width);
        icon_cache.draw(
            &mut canvas,
            1.0,
            Icon::Minus,
            Size::S16,
            (-8.0, 1),
            0x00_ff_00,
        );
        assert_eq!(pixels[9 * width], 0x00_ff_00);
        assert_eq!(pixels[9 * width + 6], red);
    }
}
