//! Значки интерфейса и типов файлов: выбирает значок и цвет по имени файла (`file_icon`,
//! `file_kind`), рисует значки со сглаживанием и хранит их растры в кэше. Сами значки - в `set`.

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
        let width = canvas.rect.width as i32;
        let (first_column, last_column) = (
            (-left).clamp(0, side as i32),
            (width - left).clamp(0, side as i32),
        );
        if first_column >= last_column {
            return;
        }
        for (row, row_coverage) in raster.chunks_exact(side).enumerate() {
            let y = top + row as i32;
            if y < 0 {
                continue;
            }
            let start = (left + first_column) as usize;
            let Some(pixels) = canvas
                .row(y as usize)
                .get_mut(start..start + (last_column - first_column) as usize)
            else {
                break;
            };
            for (pixel, &coverage) in pixels
                .iter_mut()
                .zip(&row_coverage[first_column as usize..])
            {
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

/// Имена или расширения, значок и тип файла, который задаёт цвет.
type Entry = (&'static [&'static str], Icon, Option<FileKind>);

/// Значки по полному имени файла (без учёта регистра).
const BY_NAME: [Entry; 5] = [
    (&["dockerfile"], Icon::LogoDocker, None),
    (&["makefile"], Icon::Terminal, None),
    (
        &["license", "license.md", "copying"],
        Icon::LogoLicense,
        None,
    ),
    (
        &[".gitignore", ".gitattributes", ".gitmodules"],
        Icon::LogoGit,
        None,
    ),
    (&[".editorconfig"], Icon::Sliders, Some(FileKind::Config)),
];

/// Значки по расширению (без учёта регистра). У языков это логотипы цвета своего типа.
const BY_EXTENSION: [Entry; 37] = [
    (&["php"], Icon::LogoPhp, Some(FileKind::Php)),
    (&["rs"], Icon::LogoRust, Some(FileKind::Rust)),
    (
        &["js", "mjs", "cjs"],
        Icon::LogoJavascript,
        Some(FileKind::Script),
    ),
    (&["ts"], Icon::LogoTypescript, Some(FileKind::Script)),
    (&["jsx", "tsx"], Icon::LogoReact, Some(FileKind::Script)),
    (&["vue"], Icon::LogoVuedotjs, Some(FileKind::Script)),
    (&["html", "htm"], Icon::LogoHtml5, Some(FileKind::Markup)),
    (&["xml"], Icon::Code, Some(FileKind::Markup)),
    (&["twig"], Icon::LogoSymfony, Some(FileKind::Markup)),
    (&["css"], Icon::LogoCss, Some(FileKind::Style)),
    (&["scss", "sass"], Icon::LogoSass, Some(FileKind::Style)),
    (&["less"], Icon::LogoLess, Some(FileKind::Style)),
    (&["json"], Icon::LogoJson, Some(FileKind::Json)),
    (&["md"], Icon::LogoMarkdown, Some(FileKind::Markdown)),
    (&["toml"], Icon::LogoToml, Some(FileKind::Config)),
    (&["yml", "yaml"], Icon::LogoYaml, Some(FileKind::Config)),
    (
        &["conf", "ini", "cfg", "env"],
        Icon::Sliders,
        Some(FileKind::Config),
    ),
    (&["svg"], Icon::LogoSvg, Some(FileKind::Image)),
    (
        &["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"],
        Icon::Image,
        Some(FileKind::Image),
    ),
    (&["py"], Icon::LogoPython, Some(FileKind::Shell)),
    (
        &["sh", "bash", "zsh"],
        Icon::LogoGnubash,
        Some(FileKind::Shell),
    ),
    (&["lock"], Icon::Lock, Some(FileKind::Config)),
    (
        &["sql", "db", "sqlite"],
        Icon::Database,
        Some(FileKind::Sql),
    ),
    (&["csv", "tsv"], Icon::Table, Some(FileKind::Sql)),
    (
        &["zip", "gz", "tar", "7z", "xz"],
        Icon::Archive,
        Some(FileKind::Archive),
    ),
    (&["pdf"], Icon::Book, None),
    (&["mp4", "webm", "mkv", "mov", "avi"], Icon::Film, None),
    (&["ttf", "otf", "woff", "woff2"], Icon::Type, None),
    (&["go"], Icon::LogoGo, None),
    (&["c", "h"], Icon::LogoC, None),
    (&["cpp", "cc", "hpp"], Icon::LogoCplusplus, None),
    (&["java"], Icon::LogoJava, None),
    (&["lua"], Icon::LogoLua, None),
    (&["rb"], Icon::LogoRuby, None),
    (&["kt"], Icon::LogoKotlin, None),
    (&["swift"], Icon::LogoSwift, None),
    (&["txt", "log"], Icon::FileText, None),
];

pub fn file_icon(name: &str) -> Icon {
    entry(name).map_or(Icon::File, |&(_, icon, _)| icon)
}

/// Тип файла с именем `name`, по которому выбирается цвет значка. `None` - значок цвета третичного
/// текста.
pub(crate) fn file_kind(name: &str) -> Option<FileKind> {
    entry(name).and_then(|&(.., kind)| kind)
}

fn entry(name: &str) -> Option<&'static Entry> {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    // `Dockerfile.dev` считается тем же Dockerfile.
    let is_dockerfile = name
        .get(..11)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("dockerfile."));
    let full_name = if is_dockerfile { "dockerfile" } else { name };
    let has_name =
        |names: &[&str], name: &str| names.iter().any(|listed| listed.eq_ignore_ascii_case(name));
    let by_name = BY_NAME
        .iter()
        .find(|(names, ..)| has_name(names, full_name));

    by_name
        .or_else(|| (BY_EXTENSION.iter()).find(|(extensions, ..)| has_name(extensions, extension)))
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
        assert_eq!(file_icon("README"), Icon::File);
        assert_eq!(file_icon(".env"), Icon::Sliders);
        assert_eq!(file_icon("Dockerfile.dev"), file_icon("dockerfile"));
        assert_eq!(file_icon("dockerfile-notes.md"), file_icon("a.md"));
        assert_eq!(file_kind("a.PHP"), Some(FileKind::Php));
        assert_eq!(file_kind("x.tsx"), Some(FileKind::Script));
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
