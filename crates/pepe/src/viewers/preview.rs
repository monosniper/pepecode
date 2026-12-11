//! Разбор текста для предпросмотра справа в фоновом потоке: Markdown - в блоки документа,
//! CSV и TSV - в разметку таблицы, SVG - в растр. Отрисовка берёт готовое.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc::Sender},
};

use pepe_core::Snapshot;

pub use pepe_ui::table::{NARROW, Shape, cells};

use crate::text::Phrase;
use crate::{
    infra::proxy::Proxy,
    markdown::{self, Block},
    viewers::{
        picture::{Picture, is_svg},
        preview_images::Images,
    },
};

/// Готовое для предпросмотра.
#[derive(Debug, Clone)]
pub enum Preview {
    Markdown(Arc<Vec<Block>>),
    Table(Arc<Shape>),
    Svg(Arc<Svg>),
}

/// Растр SVG: последняя удачная картинка и ошибка разбора нынешнего текста.
#[derive(Debug)]
pub struct Svg {
    pub picture: Option<Arc<Picture>>,
    pub error: Option<String>,
}

/// Файл крупнее не разбирается для предпросмотра: блоки раскладываются по ширине в потоке
/// окна, на 1 МБ Markdown это 12 мс.
pub const LIMIT: usize = 256 << 10;

/// Надпись вместо предпросмотра файла крупнее `LIMIT`.
pub fn too_large() -> Preview {
    let note = Phrase::PreviewTooBig(LIMIT >> 10).to_string();

    Preview::Markdown(Arc::new(markdown::blocks(&note)))
}

/// Есть ли у файла предпросмотр справа: Markdown, таблица или SVG.
pub fn has(path: &Path) -> bool {
    crate::lang::syntax::Language::of(path) == Some(crate::lang::syntax::Language::Markdown)
        || is_table(path)
        || is_svg(path)
}

/// Готовое для предпросмотра текста `text` файла `path`; картинки Markdown берутся из
/// `images`. Вызывать не из UI-потока.
pub fn parse(path: &Path, text: &str, images: &mut Images) -> Preview {
    if is_table(path) {
        return Preview::Table(Arc::new(measure(text)));
    }
    if is_svg(path) {
        let svg = match crate::viewers::picture::svg(text) {
            Ok(picture) => Svg {
                picture: Some(Arc::new(picture)),
                error: None,
            },
            Err(error) => Svg {
                picture: None,
                error: Some(error),
            },
        };
        return Preview::Svg(Arc::new(svg));
    }

    let blocks = markdown::blocks_with(text, &mut |src| images.load(path, src));

    Preview::Markdown(Arc::new(blocks))
}

/// Новое готовое `ready` на место прежнего `old`: SVG с ошибкой разбора держит последнюю
/// удачную картинку.
pub fn keep_last(old: Option<&Preview>, ready: Preview) -> Preview {
    match (old, ready) {
        (Some(Preview::Svg(old)), Preview::Svg(new)) if new.picture.is_none() => {
            Preview::Svg(Arc::new(Svg {
                picture: old.picture.clone(),
                error: new.error.clone(),
            }))
        }
        (_, ready) => ready,
    }
}

/// Поток разбора: просьба - снимок текста файла, ответ - путь и разобранное. Из
/// накопившихся просьб о файле разбирается последняя, от пришедшей позже всех.
pub fn worker(proxy: Proxy<(PathBuf, Preview)>) -> Sender<Snapshot> {
    let same = |one: &Snapshot, other: &Snapshot| one.path() == other.path();
    let mut images = Images::default();

    crate::infra::work_queue::worker(
        "предпросмотр",
        move |all| crate::infra::work_queue::newest_first(all, same),
        move |snapshot: Snapshot| {
            let (path, text) = (snapshot.path().to_owned(), snapshot.text());
            let ready = parse(&path, &text, &mut images);
            proxy.send_event((path, ready))
        },
    )
}

/// По скольким первым строкам считаются ширины колонок.
const SAMPLE: usize = 2000;
/// Наибольшая ширина колонки в знаках.
const WIDE: usize = 40;

/// Разметка таблицы по тексту `text`: разделитель - по первой строке, ширины - по первым
/// `SAMPLE` строкам. Вызывать не из UI-потока.
pub fn measure(text: &str) -> Shape {
    let mut lines = (crate::lang::syntax::lines(text.as_bytes()))
        .map(|range| &text[range])
        .peekable();
    let separator = separator(lines.peek().copied().unwrap_or_default());
    let mut widths: Vec<usize> = Vec::new();
    for line in lines.by_ref().take(SAMPLE) {
        for (column, cell) in cells(line, separator).iter().enumerate() {
            let size = cell.chars().count().clamp(NARROW, WIDE);
            match widths.get_mut(column) {
                Some(width) => *width = (*width).max(size),
                None => widths.push(size),
            }
        }
    }

    Shape { separator, widths }
}

/// Таблица ли файл: CSV или TSV по расширению.
pub fn is_table(path: &Path) -> bool {
    (path.extension().and_then(|extension| extension.to_str()))
        .is_some_and(|extension| ["csv", "tsv"].contains(&extension.to_ascii_lowercase().as_str()))
}

/// Разделитель колонок: самый частый вне кавычек знак из `,`, `;`, табуляции и `|` в строке.
fn separator(line: &str) -> char {
    let count = |sign: char| {
        let mut quoted = false;
        line.chars()
            .filter(|&other| {
                quoted ^= other == '"';
                !quoted && other == sign
            })
            .count()
    };

    [',', ';', '\t', '|']
        .into_iter()
        .max_by_key(|&sign| count(sign))
        .filter(|&sign| count(sign) > 0)
        .unwrap_or(',')
}

/// Предпросмотр текста файла: готовое, номер текста, разбор которого уже спрошен, масштаб
/// картинки SVG (`None` - вписана целиком).
#[derive(Debug, Default)]
pub(crate) struct Previewed {
    pub(crate) preview: Option<Preview>,
    asked: Option<u64>,
    pub(crate) zoom: Option<crate::paint::Zoom>,
}

/// Что делать с предпросмотром нового текста.
#[derive(Debug, PartialEq)]
pub(crate) enum PreviewAsk {
    /// О нём уже спросили.
    Asked,
    /// Файл крупнее порога: вместо предпросмотра - надпись.
    TooLarge,
    /// Текст уходит на разбор.
    Parse,
}

impl super::Viewers {
    /// Предпросмотр файла `path`.
    pub(crate) fn previewed_of(&self, path: &Path) -> Option<&Previewed> {
        self.previews.get(path)
    }

    /// Предпросмотр текста `buffer` спрошен.
    pub(crate) fn ask_preview(&mut self, buffer: &pepe_core::Buffer) -> PreviewAsk {
        let known = self.previews.entry(buffer.path().to_owned()).or_default();
        if known.asked == Some(buffer.revision()) {
            return PreviewAsk::Asked;
        }
        known.asked = Some(buffer.revision());
        if buffer.len_bytes() > LIMIT {
            known.preview = Some(too_large());
            return PreviewAsk::TooLarge;
        }

        PreviewAsk::Parse
    }

    /// Предпросмотр файла `path` разобран.
    pub(crate) fn previewed(&mut self, path: PathBuf, ready: Preview) {
        let known = self.previews.entry(path).or_default();
        known.preview = Some(keep_last(known.preview.as_ref(), ready));
    }

    /// Масштаб картинки предпросмотра файла `path`.
    pub(crate) fn set_zoom(&mut self, path: &Path, zoom: Option<crate::paint::Zoom>) {
        if let Some(known) = self.previews.get_mut(path) {
            known.zoom = zoom;
        }
    }

    /// Номер текста файла `path`, разбор которого для предпросмотра спрошен.
    #[cfg(test)]
    pub(crate) fn preview_asked(&self, path: &Path) -> Option<u64> {
        self.previews.get(path)?.asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_is_asked_once_per_text() {
        let (mut app, _events) = crate::app::tests::with_tab("a.md", "# a");
        let parts = &mut app.parts;
        let buffer = parts.texts[&parts.panes[0]].buffer();
        assert_eq!(parts.viewers.ask_preview(buffer), PreviewAsk::Parse);
        assert_eq!(parts.viewers.ask_preview(buffer), PreviewAsk::Asked);
    }

    #[test]
    fn large_file_gets_a_note_instead_of_a_preview() {
        let text = "слово ".repeat(LIMIT / 10);
        let (mut app, _events) = crate::app::tests::with_tab("large.md", &text);
        app.parts.viewers.set_preview(true);
        app.ask_preview();
        let path = app.parts.texts[&app.parts.panes[0]].buffer().path();
        assert!(
            app.parts
                .viewers
                .previewed_of(path)
                .is_some_and(|known| known.preview.is_some())
                && !app.parts.viewers.preview_started()
        );
    }

    #[test]
    fn cells_respect_quotes_and_separator_is_guessed() {
        assert_eq!(
            cells("a,\"b,c\",\"d \"\"e\"\"\"", ','),
            ["a", "b,c", "d \"e\""]
        );
        assert_eq!(separator("id;name;\"x,y\""), ';');
        assert_eq!(separator("a\tb\tc"), '\t');
        assert_eq!(separator("одно"), ',');
    }

    #[test]
    fn widths_are_measured_by_the_longest_cell() {
        let shape = measure("id;имя;сумма\n1;\"Иванов; И.\";10.5\n2;Петров;7\n\n3\n");
        assert_eq!(shape.separator, ';');
        assert_eq!(shape.widths, [3, 10, 5]);
    }

    #[test]
    fn svg_preview_follows_edits_and_keeps_the_last_picture_on_error() {
        let path = Path::new("a/Logo.SVG");
        assert!(has(path));
        let svg = |width| {
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="10"/>"#)
        };
        let size = |preview: &Preview| match preview {
            Preview::Svg(svg) => {
                (svg.picture.as_ref()).map(|picture| (picture.width, picture.height))
            }
            _ => None,
        };
        let parse = |path, text: &str| parse(path, text, &mut Images::default());
        let first = parse(path, &svg(10));
        assert_eq!(size(&first), Some((1024, 1024)));
        let edited = keep_last(Some(&first), parse(path, &svg(20)));
        assert_eq!(size(&edited), Some((1024, 512)));
        let broken = keep_last(Some(&edited), parse(path, "<svg"));
        assert_eq!(size(&broken), Some((1024, 512)));
        assert!(matches!(&broken, Preview::Svg(svg) if svg.error.is_some()));
        let fixed = keep_last(Some(&broken), parse(path, &svg(10)));
        assert!(matches!(&fixed, Preview::Svg(svg) if svg.error.is_none()));
    }

    #[test]
    fn lone_carriage_return_ends_a_row() {
        let shape = measure("a,b\rcccccccc,dddddddd");
        assert_eq!(shape.widths, [8, 8]);
        let shape = measure("aaaa,b\r\nc,dddd\r\n");
        assert_eq!(shape.widths, [4, 4]);
    }
}
