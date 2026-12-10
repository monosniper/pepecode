//! Кэш разложенных подписей интерфейса.

use std::{borrow::Cow, collections::HashMap};

use cosmic_text::FontSystem;

use crate::paint::{Face, LaidOutLines, Painter, shape_with};

/// Число подписей, после которого кэш подписей сбрасывается.
const LABELS: usize = 2048;

/// Кэш разложенных подписей: подпись и номер кадра, в котором она была нужна последний раз.
/// Масштаб сменился - кэш пустеет; переполнился - уходят подписи, не нужные в прошлом кадре
/// (ячейки таблиц, пути, строки авторов), а частые остаются.
#[derive(Default)]
pub(crate) struct Labels {
    scale: f32,
    frame: u64,
    /// Кадр последней чистки: чистка - не чаще раза в кадр.
    last_cleanup: u64,
    /// Подписи по начертаниям, в порядке `Face::ALL`.
    laid: [HashMap<String, (LaidOutLines, u64)>; Face::ALL.len()],
}

impl Labels {
    /// Начался новый кадр.
    pub(in crate::paint) fn next_frame(&mut self) {
        self.frame += 1;
    }

    /// Забывает подписи начертания `face`: его кегль сменился.
    pub(in crate::paint) fn forget(&mut self, face: Face) {
        self.laid[face as usize].clear();
    }
}

/// Разложенная начертанием `face` подпись `text` из кэша; строка ключа выделяется только при
/// промахе.
pub(in crate::paint) fn label<'a>(
    labels: &'a mut Labels,
    fonts: &mut FontSystem,
    face: Face,
    text: impl AsRef<str>,
    scale: f32,
) -> &'a LaidOutLines {
    let text = text.as_ref();
    if labels.scale != scale {
        labels.scale = scale;
        labels.laid.iter_mut().for_each(HashMap::clear);
    }
    let count: usize = labels.laid.iter().map(HashMap::len).sum();
    if count > LABELS && labels.last_cleanup != labels.frame {
        labels.last_cleanup = labels.frame;
        let recent = labels.frame.saturating_sub(1);
        for laid in &mut labels.laid {
            laid.retain(|_, (_, used)| *used >= recent);
        }
    }
    let frame = labels.frame;
    let laid = &mut labels.laid[face as usize];
    if let Some((_, used)) = laid.get_mut(text) {
        *used = frame;
    } else {
        laid.insert(
            text.to_owned(),
            (shape_with(fonts, text, scale, face), frame),
        );
    }

    &laid[text].0
}

impl Painter {
    /// Подпись `text` начертанием `face`, укороченная с многоточием до ширины `room`; длина
    /// подбирается делением пополам.
    pub(in crate::paint) fn fit<'a>(
        &mut self,
        face: Face,
        text: &'a str,
        room: f32,
        scale: f32,
    ) -> Cow<'a, str> {
        if self.measure(face, text, scale) <= room {
            return text.into();
        }
        let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        let (mut fits, mut over) = (0, ends.len());
        while over - fits > 1 {
            let middle = (fits + over) / 2;
            let short = format!("{}…", &text[..ends[middle]]);
            match self.measure(face, &short, scale) <= room {
                true => fits = middle,
                false => over = middle,
            }
        }

        format!("{}…", &text[..ends[fits]]).into()
    }

    /// Подпись `text`, укороченная с начала многоточием до ширины `room`: у пути важен конец.
    pub(in crate::paint) fn fit_start<'a>(
        &mut self,
        face: Face,
        text: &'a str,
        room: f32,
        scale: f32,
    ) -> Cow<'a, str> {
        if self.measure(face, text, scale) <= room {
            return text.into();
        }
        let starts: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        let (mut over, mut fits) = (0, starts.len());
        while fits - over > 1 {
            let middle = (fits + over) / 2;
            let short = format!("…{}", &text[starts[middle]..]);
            match self.measure(face, &short, scale) <= room {
                true => fits = middle,
                false => over = middle,
            }
        }

        match starts.get(fits) {
            Some(&at) => format!("…{}", &text[at..]).into(),
            None => "…".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_label_is_cut_with_an_ellipsis_to_its_room() {
        let mut painter = Painter::new();
        let text = "SessionServiceInterface.php";
        let full = painter.measure(Face::Body, text, 1.0);
        assert_eq!(painter.fit(Face::Body, text, full, 1.0), text);
        let short = painter.fit(Face::Body, text, full / 2.0, 1.0).into_owned();
        assert!(short.ends_with('…') && short.len() > 4, "{short}");
        assert!(painter.measure(Face::Body, &short, 1.0) <= full / 2.0);
        let longer = format!("{}…", &text[..short.len() - '…'.len_utf8() + 1]);
        assert!(painter.measure(Face::Body, longer, 1.0) > full / 2.0);
        assert_eq!(painter.fit(Face::Body, text, 0.0, 1.0), "…");
    }

    #[test]
    fn label_cache_drops_only_labels_unused_lately() {
        let mut painter = Painter::new();
        let Painter { labels, fonts, .. } = &mut painter;
        label(labels, fonts, Face::Caption, "строка статуса", 1.0);
        for index in 0..=LABELS {
            label(labels, fonts, Face::Code, index.to_string(), 1.0);
        }
        // Следующий кадр: нужна только строка статуса - старые ячейки уходят, она остаётся.
        labels.next_frame();
        labels.next_frame();
        label(labels, fonts, Face::Caption, "строка статуса", 1.0);
        label(labels, fonts, Face::Code, "новое", 1.0);
        assert!(labels.laid[Face::Caption as usize].contains_key("строка статуса"));
        assert!(labels.laid.iter().map(HashMap::len).sum::<usize>() <= 3);
    }
}
