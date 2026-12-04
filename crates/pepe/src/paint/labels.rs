//! Кэш разложенных подписей и иконок интерфейса.

use std::collections::HashMap;

use cosmic_text::FontSystem;

use super::{Canvas, Laid, Painter, draw, icons, shape, shape_with};

/// Число подписей, после которого кэш подписей сбрасывается.
const LABELS: usize = 2048;

/// Кэш разложенных подписей: подпись и номер кадра, в котором она была нужна последний раз.
/// Масштаб сменился - кэш пустеет; переполнился - уходят подписи, не нужные в прошлом кадре
/// (ячейки таблиц, пути, строки авторов), а частые остаются.
#[derive(Default)]
pub struct Labels {
    scale: f32,
    frame: u64,
    /// Кадр последней чистки: чистка - не чаще раза в кадр.
    swept: u64,
    laid: HashMap<String, (Laid, u64)>,
}

impl Labels {
    /// Начался новый кадр.
    pub(super) fn next_frame(&mut self) {
        self.frame += 1;
    }
}

/// Разложенная подпись `text` из кэша; строка ключа выделяется только при промахе.
pub(super) fn label<'a>(
    labels: &'a mut Labels,
    fonts: &mut FontSystem,
    text: impl AsRef<str>,
    scale: f32,
) -> &'a Laid {
    let text = text.as_ref();
    if labels.scale != scale {
        (labels.scale, labels.laid) = (scale, HashMap::new());
    }
    if labels.laid.len() > LABELS && labels.swept != labels.frame {
        labels.swept = labels.frame;
        let recent = labels.frame.saturating_sub(1);
        labels.laid.retain(|_, (_, used)| *used >= recent);
    }
    let frame = labels.frame;
    if let Some((_, used)) = labels.laid.get_mut(text) {
        *used = frame;
    } else {
        labels
            .laid
            .insert(text.to_owned(), (shape(fonts, text, scale), frame));
    }

    &labels.laid[text].0
}

impl Painter {
    /// Рисует иконку `sign` цветом `color` от точки (`left`, `top`).
    pub(super) fn sign(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        sign: char,
        left: f32,
        top: i32,
        color: u32,
    ) {
        if self.signs.0 != scale {
            self.signs = (scale, HashMap::new());
        }
        let fonts = &mut self.fonts;
        let laid = (self.signs.1.entry(sign)).or_insert_with(|| {
            shape_with(fonts, sign.encode_utf8(&mut [0; 4]), scale, icons::FAMILY)
        });
        draw(
            canvas,
            &mut self.fonts,
            &mut self.glyphs,
            laid,
            left,
            top,
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_cache_drops_only_labels_unused_lately() {
        let mut painter = Painter::new();
        let Painter { labels, fonts, .. } = &mut painter;
        label(labels, fonts, "строка статуса", 1.0);
        for index in 0..=LABELS {
            label(labels, fonts, index.to_string(), 1.0);
        }
        // Следующий кадр: нужна только строка статуса - старые ячейки уходят, она остаётся.
        labels.next_frame();
        labels.next_frame();
        label(labels, fonts, "строка статуса", 1.0);
        label(labels, fonts, "новое", 1.0);
        assert!(labels.laid.contains_key("строка статуса"));
        assert!(labels.laid.len() <= 3);
    }
}
