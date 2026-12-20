//! Картинка в предпросмотре Markdown: растр, вписанный по ширине документа не крупнее
//! натурального размера, или заглушка со значком и подписью, как пустое место под картинку в
//! браузере, когда файла нет, он не читается или адрес в сети.

use std::sync::Arc;

use super::{BlockBackground, Document, Type};
use crate::draw::base::{
    Rect, draw_slanted,
    kit::{Canvas, Icon, Rasters, Size},
    shape_font,
};
use crate::markdown::{Block, Image};
use crate::{
    picture::Picture,
    theme::{ROMAN, Theme},
};

/// Заглушка: высота, поля, промежуток после значка, радиус - при масштабе 1.
pub(crate) const STAND: f32 = 36.0;
pub(crate) const STAND_PAD: f32 = 12.0;
pub(crate) const STAND_GAP: f32 = 8.0;
pub(crate) const STAND_RADIUS: f32 = 6.0;

/// Растры картинок, уменьшенные до их места в документе на фоне: картинка, ширина, высота и
/// цвет фона. Живут между раскладками: правка текста не уменьшает картинки заново.
#[derive(Default)]
pub(crate) struct ScaledImages(Vec<(Arc<Picture>, Key, Vec<u32>)>);

/// Ширина, высота и цвет фона уменьшенного растра.
pub(crate) type Key = (usize, usize, u32);

impl ScaledImages {
    pub(crate) fn get(&mut self, picture: &Arc<Picture>, key: Key) -> &[u32] {
        let same = |(known, ..): &(Arc<Picture>, _, _)| Arc::ptr_eq(known, picture);
        if let Some(at) = (self.0.iter()).position(|entry| same(entry) && entry.1 == key) {
            return &self.0[at].2;
        }
        self.0.retain(|entry| !same(entry));
        let pixels = crate::picture::shrink(picture, (key.0, key.1));
        let blended = (pixels.into_iter())
            .map(|pixel| crate::draw::base::blend(key.2, pixel & 0xff_ffff, pixel >> 24))
            .collect();
        self.0.push((Arc::clone(picture), key, blended));

        self.0.last().map_or(&[], |entry| &entry.2)
    }

    /// Оставляет растры только картинок блоков `blocks`.
    pub(super) fn keep(&mut self, blocks: &[Block]) {
        self.0.retain(|(picture, ..)| {
            (blocks.iter())
                .any(|block| picture_of(block).is_some_and(|known| Arc::ptr_eq(known, picture)))
        });
    }
}

/// Растр картинки блока.
fn picture_of(block: &Block) -> Option<&Arc<Picture>> {
    match &block.kind {
        crate::markdown::Kind::Image(image) => image.shown.as_ref().map(|shown| &shown.picture),
        _ => None,
    }
}

/// Подпись заглушки: текст `alt`, без него - имя файла из адреса.
fn caption(block: &Block, image: &Image) -> String {
    let alt: String = block.runs.iter().map(|run| run.text.as_str()).collect();
    match alt.trim() {
        "" => (image.src.rsplit('/').next())
            .unwrap_or_default()
            .to_owned(),
        alt => alt.to_owned(),
    }
}

/// Кладёт место картинки блока номер `index` между `left` и `right` с верхом `top`; отдаёт
/// его высоту.
pub(super) fn lay_out_image(
    document: &mut Document,
    fonts: &mut cosmic_text::FontSystem,
    (block, index, image): (&Block, usize, &Image),
    (left, right): (f32, f32),
    top: f32,
    scale: f32,
) -> f32 {
    let room = (right - left).max(1.0);
    let (plate, width, tall) = match &image.shown {
        Some(shown) => {
            let natural = (
                shown.natural.0 as f32 * scale,
                shown.natural.1 as f32 * scale,
            );
            let width = natural.0.min(room).round().max(1.0);
            let tall = (natural.1 * width / natural.0.max(1.0)).round().max(1.0);
            (BlockBackground::Picture(index), width, tall)
        }
        None => {
            let text = document.width(fonts, Type::Prose, &caption(block, image), scale);
            let inner = Size::S16.width(scale) + (2.0 * STAND_PAD + STAND_GAP) * scale;
            (
                BlockBackground::Stand(index),
                (inner + text).min(room),
                STAND * scale,
            )
        }
    };
    document
        .backgrounds
        .push((plate, left, left + width, top, tall));

    tall
}

/// Что нужно для рисования картинки: шрифты, глифы, значки и уменьшенные растры.
pub(super) type Tools<'a> = (
    &'a mut cosmic_text::FontSystem,
    &'a mut cosmic_text::SwashCache,
    &'a mut Rasters,
    &'a mut ScaledImages,
);

/// Рисует картинку блока `block` в месте `rect` холста; отдаёт адрес, куда ведёт щелчок по
/// ней: ссылка вокруг картинки или адрес в сети у заглушки.
pub(super) fn draw(
    canvas: &mut Canvas,
    (fonts, glyphs, icons, scaled): Tools,
    (theme, scale): (&Theme, f32),
    block: &Block,
    rect: Rect,
) -> Option<String> {
    let crate::markdown::Kind::Image(image) = &block.kind else {
        return None;
    };
    let right = rect.left + rect.width;
    match &image.shown {
        Some(shown) => {
            let size = (rect.width as usize, rect.height);
            let pixels = scaled.get(&shown.picture, (size.0, size.1, theme.background));
            let at = (rect.left.round() as usize, i64::from(rect.top));
            canvas.blit((pixels, size.0), size.1, at.0, at.1);
        }
        None => {
            let hair = scale.max(1.0);
            let (edge, fill) = (theme.hair, theme.inset);
            let rounded = (STAND_RADIUS * scale, hair);
            let place = (rect.top, rect.height);
            canvas.ringed((rect.left, right), place, rounded, (edge, fill));
            let x = rect.left + STAND_PAD * scale;
            let icon_top = Size::S16.top(rect.top, rect.height, scale);
            icons.draw(
                canvas,
                scale,
                Icon::Image,
                Size::S16,
                (x, icon_top),
                theme.dim,
            );
            let font = Type::Prose.font(scale);
            let laid = shape_font(fonts, &caption(block, image), font);
            let x = x + Size::S16.width(scale) + STAND_GAP * scale;
            let y = rect.top + ((rect.height as f32 - font.line) / 2.0).round() as i32;
            // Подпись шире места обрезается у правого поля заглушки.
            let inside = (right - STAND_PAD * scale).max(0.0) as usize;
            let mut part = canvas.part(0, 0, inside, canvas.area.height);
            draw_slanted(
                &mut part,
                (fonts, glyphs),
                &laid,
                (x, y),
                (theme.muted, ROMAN),
            );
        }
    }
    let remote = (image.shown.is_none() && image.remote()).then(|| image.src.clone());

    image.link.clone().or(remote)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::base::{
        Painter,
        drawn::{self, Kind},
    };
    use crate::markdown::ImageRaster;

    /// Растр `width` x `height` с натуральным размером тем же.
    fn shown(width: usize, height: usize) -> ImageRaster {
        let picture = Picture {
            width,
            height,
            pixels: vec![0xffff_0000; width * height],
            frames: Vec::new(),
        };

        ImageRaster {
            picture: Arc::new(picture),
            natural: (width, height),
        }
    }

    /// Кадр предпросмотра шириной 600 по тексту `text`; растры картинок по адресу - `load`.
    fn paint(
        text: &str,
        load: &mut dyn FnMut(&str) -> Option<ImageRaster>,
    ) -> (Painter, Vec<drawn::Drawn>) {
        let editor = crate::draw::base::tests::editor("pictures.md", text);
        let found = Arc::new(crate::markdown::blocks_with(text, load));
        let mut painter = Painter::new();
        let mut pixels = vec![0; 600 * 800];
        let mut canvas = crate::draw::base::tests::whole(&mut pixels, 600);
        painter.begin();
        painter.markdown(&mut canvas, 1.0, (&editor, None), &found);

        (painter, drawn::list())
    }

    #[test]
    fn picture_fits_the_width_without_growing_and_keeps_its_proportions() {
        let text = "![a](wide.png)\n\n![b](small.png)\n";
        let mut load = |src: &str| match src {
            "wide.png" => Some(shown(2000, 1000)),
            _ => Some(shown(100, 50)),
        };
        let (_, list) = paint(text, &mut load);
        let pictures: Vec<_> = (list.iter())
            .filter(|drawn| drawn.kind == Kind::Picture)
            .map(|drawn| drawn.place)
            .collect();
        assert_eq!(pictures.len(), 2);
        // Ширина документа 600 без полей 24 и 32.
        assert_eq!((pictures[0].left, pictures[0].width()), (24.0, 544.0));
        assert_eq!(pictures[0].bottom - pictures[0].top, 272.0);
        assert_eq!(pictures[1].width(), 100.0);
        assert_eq!(pictures[1].bottom - pictures[1].top, 50.0);
        assert!(pictures[1].top >= pictures[0].bottom);
        // Подпись картинки не рисуется текстом.
        assert!(drawn::text(&list, "a").is_none());
    }

    #[test]
    fn missing_and_remote_pictures_are_stands_with_their_alt_and_only_remote_is_a_link() {
        let text = "до\n\n![Схема](missing.png)\n\n![](https://example.com/logo.png)\n\n\
                    [![Сборка](gone.png)](https://ci.example.com)\n\nпосле\n";
        let (painter, list) = paint(text, &mut |_| None);
        for caption in ["Схема", "logo.png", "Сборка"] {
            let label = drawn::text(&list, caption).unwrap();
            assert_eq!(drawn::icon_at(&list, label), Some(Icon::Image), "{caption}");
            assert_eq!(label.color, painter.theme.muted);
        }
        assert!(!list.iter().any(|drawn| drawn.kind == Kind::Picture));
        let links: Vec<_> = (0..3)
            .filter_map(|index| painter.link(index))
            .map(|link| link.url.as_str())
            .collect();
        assert_eq!(
            links,
            ["https://example.com/logo.png", "https://ci.example.com"]
        );
        // Копирование всего текста идёт мимо картинок и их подписей.
        let all = painter.markdown_text(
            crate::draw::base::MarkdownSpot::default(),
            crate::draw::base::MarkdownSpot {
                block: usize::MAX,
                offset: 0,
            },
        );
        assert_eq!(all, "до\n\nпосле");
    }
}
