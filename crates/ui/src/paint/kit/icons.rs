//! Значки интерфейса и типов файлов: набор ДС (`set`), растр со сглаживанием и его кэш; значок
//! типа файла с цветом (`file_sign`), значок на плашке (`icon_badge`).

mod set;

use std::collections::HashMap;

use zeno::{Cap, Join, Mask, Stroke, Transform};

pub use set::Icon;

use super::{Canvas, blend};
use crate::paint::size;
use crate::theme::FileKind;

/// Часть рисунка: путь SVG в сетке мастера, обведённый линией или залитый.
pub(in crate::paint) enum Part {
    Line(&'static str),
    Fill(&'static str),
}

/// Мастер значка ДС: 12 - бейджи, пилюли, флажки; 16 - строки, кнопки, меню, заголовок;
/// 20 - пустые состояния и крупные значки просмотра.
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
        crate::paint::size(self.spec().0, scale)
    }

    /// Сторона значка в пикселях для раскладки рядом с текстом.
    pub(crate) fn width(self, scale: f32) -> f32 {
        self.side(scale) as f32
    }

    /// Верх значка посередине полосы с верхом `top` и высотой `height`.
    pub(crate) fn top(self, top: i32, height: usize, scale: f32) -> i32 {
        top + (height as i32 - self.side(scale) as i32) / 2
    }
}

/// Растры значков при одном масштабе: доли покрытия по строкам квадрата со стороной значка.
#[derive(Default)]
pub(in crate::paint) struct Rasters {
    scale: f32,
    done: HashMap<(Icon, Size), Vec<u8>>,
}

impl Rasters {
    /// Растр значка `icon` мастера `size` при масштабе `scale`; масштаб сменился - кэш пустеет.
    pub(in crate::paint) fn get(&mut self, icon: Icon, size: Size, scale: f32) -> &[u8] {
        if self.scale != scale {
            *self = Self {
                scale,
                done: HashMap::new(),
            };
        }

        (self.done.entry((icon, size))).or_insert_with(|| raster(icon, size, scale))
    }
}

impl Rasters {
    /// Единственное рисование значка: значок `icon` мастера `size` цветом `color` от точки `at`
    /// (левый край округляется до пикселя: линии набора стоят на сетке).
    pub(in crate::paint) fn draw(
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
            let place = (x, y, x + side as f32, y + side as f32);
            crate::paint::drawn::note(
                crate::paint::drawn::Kind::Icon(icon),
                canvas.area,
                place,
                color,
            );
        }
        let alpha = self.get(icon, size, scale);
        let left = left.round() as i32;
        let width = canvas.area.width as i32;
        let (from, to) = (
            (-left).clamp(0, side as i32),
            (width - left).clamp(0, side as i32),
        );
        if from >= to {
            return;
        }
        for (row, coverage) in alpha.chunks_exact(side).enumerate() {
            let y = top + row as i32;
            if y < 0 {
                continue;
            }
            let start = (left + from) as usize;
            let Some(pixels) = canvas
                .row(y as usize)
                .get_mut(start..start + (to - from) as usize)
            else {
                break;
            };
            for (pixel, &alpha) in pixels.iter_mut().zip(&coverage[from as usize..]) {
                *pixel = blend(*pixel, color, alpha as u32);
            }
        }
    }
}

/// Растр значка: части рисуются со сглаживанием и складываются как наложенные слои одного цвета.
fn raster(icon: Icon, size: Size, scale: f32) -> Vec<u8> {
    let (_, grid, width) = size.spec();
    let side = size.side(scale);
    let zoom = side as f32 / grid;
    let mut alpha = vec![0u8; side * side];
    let mut layer = vec![0u8; side * side];
    for part in icon.art(size) {
        layer.fill(0);
        let mut stroke = Stroke::new(width * scale);
        stroke.cap(Cap::Butt).join(Join::Miter).scale(false);
        let (path, line) = match *part {
            Part::Line(path) => (path, true),
            Part::Fill(path) => (path, false),
        };
        let mut mask = Mask::new(path);
        if line {
            mask.style(stroke);
        }
        mask.transform(Some(Transform::scale(zoom, zoom)))
            .size(side as u32, side as u32)
            .render_into(&mut layer, None);
        for (under, &over) in alpha.iter_mut().zip(&layer) {
            let (a, b) = (*under as u32, over as u32);
            *under = (a + b - a * b / 255) as u8;
        }
    }

    alpha
}

/// Имена или расширения, значок и тип файла со своим цветом.
type Entry = (&'static [&'static str], Icon, Option<FileKind>);

/// Значки по имени файла целиком (без учёта регистра).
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

/// Значки по расширению (без учёта регистра); языки - логотипами цвета своего типа.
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

/// Значок файла с именем `name`: по имени целиком, иначе по расширению, иначе общий.
pub fn file(name: &str) -> Icon {
    entry(name).map_or(Icon::File, |&(_, icon, _)| icon)
}

/// Тип файла с именем `name` для цвета значка; `None` - значок цвета третичного текста.
pub(crate) fn kind(name: &str) -> Option<FileKind> {
    entry(name).and_then(|&(.., kind)| kind)
}

fn entry(name: &str) -> Option<&'static Entry> {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    // `Dockerfile.dev` - тот же Dockerfile.
    let docker = name
        .get(..11)
        .is_some_and(|start| start.eq_ignore_ascii_case("dockerfile."));
    let whole = if docker { "dockerfile" } else { name };
    let known =
        |names: &[&str], name: &str| names.iter().any(|known| known.eq_ignore_ascii_case(name));
    let by_name = BY_NAME.iter().find(|(names, ..)| known(names, whole));

    by_name.or_else(|| (BY_EXTENSION.iter()).find(|(extensions, ..)| known(extensions, extension)))
}

/// Плашка значка (надпись посреди просмотра, карточка архива).
pub(in crate::paint) const BADGE: f32 = 36.0;

impl crate::paint::Painter {
    /// Значок типа файла с именем `name` и его цвет: цвет типа из темы, у прочих - `plain`.
    pub(in crate::paint) fn file_sign(&self, name: &str, plain: u32) -> (Icon, u32) {
        let color = kind(name).map_or(plain, |kind| self.theme.files[kind as usize]);

        (file(name), color)
    }

    /// Значок `icon` цвета `tint` посередине плашки `BADGE` с левым верхним углом `at`.
    pub(in crate::paint) fn icon_badge(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        (left, top): (f32, i32),
        (icon, tint): (Icon, u32),
    ) {
        let badge = size(BADGE, scale);
        let edge = (left, left + badge as f32);
        canvas.round(edge, top, badge, 6.0 * scale, self.theme.hover);
        let at = (
            left + (badge as f32 - Size::S20.width(scale)) / 2.0,
            Size::S20.top(top, badge, scale),
        );
        self.icons.draw(canvas, scale, icon, Size::S20, at, tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_picked_by_the_name_then_by_the_extension() {
        assert_eq!(file("main.rs"), Icon::LogoRust);
        assert_eq!(file("INDEX.PHP"), Icon::LogoPhp);
        assert_eq!(file("x.tsx"), Icon::LogoReact);
        assert_eq!(file("LICENSE"), Icon::LogoLicense);
        assert_eq!(file("Makefile"), Icon::Terminal);
        assert_eq!(file("archive.tar.gz"), Icon::Archive);
        assert_eq!(file("logo.PNG"), Icon::Image);
        assert_eq!(file("README"), Icon::File);
        assert_eq!(file(".env"), Icon::Sliders);
        assert_eq!(file("Dockerfile.dev"), file("dockerfile"));
        assert_eq!(file("dockerfile-notes.md"), file("a.md"));
        assert_eq!(kind("a.PHP"), Some(FileKind::Php));
        assert_eq!(kind("x.tsx"), Some(FileKind::Script));
        assert_eq!(kind("pack.tar.gz"), Some(FileKind::Archive));
        assert_eq!(kind("README"), None);
    }

    #[test]
    fn every_icon_rasterizes_to_its_side_at_every_scale() {
        let mut rasters = Rasters::default();
        for scale in [1.0, 1.25, 2.0] {
            for icon in Icon::ALL {
                for size in [Size::S12, Size::S16, Size::S20] {
                    let side = size.side(scale);
                    let alpha = rasters.get(icon, size, scale);
                    assert_eq!(alpha.len(), side * side, "{icon:?} {size:?} {scale}");
                    assert!(alpha.iter().any(|&a| a > 128), "{icon:?} {size:?} {scale}");
                }
            }
        }
    }

    #[test]
    fn line_of_the_16_master_is_one_crisp_pixel_at_scale_1_and_two_at_2() {
        let mut rasters = Rasters::default();
        // Минус - линия по y = 8.5 от x = 3.5 до 13.5.
        let alpha = rasters.get(Icon::Minus, Size::S16, 1.0).to_vec();
        let column = |alpha: &[u8], side: usize, x: usize| -> Vec<u8> {
            (0..side).map(|y| alpha[y * side + x]).collect()
        };
        let lit = |column: Vec<u8>| column.iter().filter(|&&a| a > 0).count();
        assert_eq!(column(&alpha, 16, 8)[8], 255);
        assert_eq!(lit(column(&alpha, 16, 8)), 1);
        let alpha = rasters.get(Icon::Minus, Size::S16, 2.0).to_vec();
        assert_eq!(lit(column(&alpha, 32, 16)), 2);
        assert_eq!(column(&alpha, 32, 16)[17], 255);
    }

    #[test]
    fn icon_is_tinted_by_its_coverage_and_clipped_by_the_canvas() {
        let mut rasters = Rasters::default();
        let (width, height) = (20, 20);
        let mut pixels = vec![0x10_10_10; width * height];
        let mut canvas = crate::paint::tests::whole(&mut pixels, width);
        let red = 0xff_00_00;
        rasters.draw(&mut canvas, 1.0, Icon::Minus, Size::S16, (2.4, 1), red);
        // Линия y = 8.5 от x = 3.5 до 13.5: строка 9 холста, полные столбцы 2 + 4..13.
        assert_eq!(pixels[9 * width + 10], red);
        assert_eq!(pixels[8 * width + 10], 0x10_10_10);
        assert_eq!(pixels[9 * width + 4], 0x10_10_10);
        // Значок за краем холста рисуется своей видимой частью.
        let mut canvas = crate::paint::tests::whole(&mut pixels, width);
        rasters.draw(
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
