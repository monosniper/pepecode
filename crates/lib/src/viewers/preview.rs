//! Разбирает текст для предпросмотра справа: Markdown - в блоки документа, CSV и TSV - в разметку
//! таблицы, SVG - в растр. Работает в потоке разбора `Preview`, отрисовка берёт готовое. Состояния
//! у модуля нет.

use std::{path::Path, sync::Arc};

pub use pepe_ui::table::{NARROW, TableColumns, cells};

use crate::text::Phrase;
use crate::{
    markdown::{self, Block},
    viewers::{
        picture::{Picture, is_svg},
        preview_images::Images,
    },
};

/// Разобранный текст, готовый к показу в предпросмотре.
#[derive(Debug, Clone)]
pub enum PreviewContent {
    Markdown(Arc<Vec<Block>>),
    Table(Arc<TableColumns>),
    Svg(Arc<Svg>),
}

/// Растр SVG: последняя удачная картинка и ошибка разбора нынешнего текста.
#[derive(Debug)]
pub struct Svg {
    pub picture: Option<Arc<Picture>>,
    pub error: Option<String>,
}

/// Файл крупнее этого не разбирается для предпросмотра: блоки раскладываются по ширине в потоке
/// окна, а на 1 МБ Markdown это занимает 12 мс.
pub const MAX_PREVIEW_SIZE: usize = 256 << 10;

/// Надпись вместо предпросмотра файла крупнее `MAX_PREVIEW_SIZE`.
pub fn too_large() -> PreviewContent {
    let text = Phrase::PreviewTooBig(MAX_PREVIEW_SIZE >> 10).to_string();

    PreviewContent::Markdown(Arc::new(markdown::blocks(&text)))
}

/// Есть ли у файла предпросмотр справа: Markdown, таблица или SVG.
pub fn has(path: &Path) -> bool {
    crate::lang::syntax::Language::of(path) == Some(crate::lang::syntax::Language::Markdown)
        || is_table(path)
        || is_svg(path)
}

/// Разбирает для предпросмотра текст `text` файла `path`; картинки Markdown загружаются через
/// `images`. Вызывать не из UI-потока.
pub fn parse(path: &Path, text: &str, images: &mut Images) -> PreviewContent {
    if is_table(path) {
        return PreviewContent::Table(Arc::new(measure(text)));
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
        return PreviewContent::Svg(Arc::new(svg));
    }

    let blocks = markdown::blocks_with(text, &mut |src| images.load(path, src));

    PreviewContent::Markdown(Arc::new(blocks))
}

/// Заменяет прежнее содержимое `previous` новым `content`. Если SVG теперь с ошибкой разбора,
/// остаётся последняя удачная картинка.
pub fn keep_last(previous: Option<&PreviewContent>, content: PreviewContent) -> PreviewContent {
    match (previous, content) {
        (Some(PreviewContent::Svg(previous)), PreviewContent::Svg(next))
            if next.picture.is_none() =>
        {
            PreviewContent::Svg(Arc::new(Svg {
                picture: previous.picture.clone(),
                error: next.error.clone(),
            }))
        }
        (_, content) => content,
    }
}

/// По скольким первым строкам считаются ширины колонок.
const SAMPLED_LINES: usize = 2000;
/// Наибольшая ширина колонки в символах.
const MAX_COLUMN_WIDTH: usize = 40;

/// Разметка таблицы из текста `text`: разделитель определяется по первой строке, ширины колонок -
/// по первым `SAMPLED_LINES` строкам. Вызывать не из UI-потока.
pub fn measure(text: &str) -> TableColumns {
    let mut lines = (crate::lang::syntax::lines(text.as_bytes()))
        .map(|range| &text[range])
        .peekable();
    let separator = separator(lines.peek().copied().unwrap_or_default());
    let mut widths: Vec<usize> = Vec::new();
    for line in lines.by_ref().take(SAMPLED_LINES) {
        for (column, cell) in cells(line, separator).iter().enumerate() {
            let cell_width = cell.chars().count().clamp(NARROW, MAX_COLUMN_WIDTH);
            match widths.get_mut(column) {
                Some(width) => *width = (*width).max(cell_width),
                None => widths.push(cell_width),
            }
        }
    }

    TableColumns { separator, widths }
}

/// Таблица ли файл, то есть CSV или TSV; судит по расширению.
pub fn is_table(path: &Path) -> bool {
    (path.extension().and_then(|extension| extension.to_str()))
        .is_some_and(|extension| ["csv", "tsv"].contains(&extension.to_ascii_lowercase().as_str()))
}

/// Разделитель колонок: тот из символов `,`, `;`, `|` и табуляции, который чаще встречается в
/// строке вне кавычек.
fn separator(line: &str) -> char {
    let count_unquoted = |sign: char| {
        let mut is_quoted = false;
        line.chars()
            .filter(|&line_sign| {
                is_quoted ^= line_sign == '"';
                !is_quoted && line_sign == sign
            })
            .count()
    };

    [',', ';', '\t', '|']
        .into_iter()
        .max_by_key(|&sign| count_unquoted(sign))
        .filter(|&sign| count_unquoted(sign) > 0)
        .unwrap_or(',')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewers::picture::SVG_SIDE_RANGE;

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
        let columns = measure("id;имя;сумма\n1;\"Иванов; И.\";10.5\n2;Петров;7\n\n3\n");
        assert_eq!(columns.separator, ';');
        assert_eq!(columns.widths, [3, 10, 5]);
    }

    #[test]
    fn svg_preview_follows_edits_and_keeps_the_last_picture_on_error() {
        let path = Path::new("a/Logo.SVG");
        assert!(has(path));
        let svg = |width| {
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="10"/>"#)
        };
        let picture_size = |preview: &PreviewContent| match preview {
            PreviewContent::Svg(svg) => {
                (svg.picture.as_ref()).map(|picture| (picture.width, picture.height))
            }
            _ => None,
        };
        let parse = |path, text: &str| parse(path, text, &mut Images::default());
        let side = SVG_SIDE_RANGE.0 as usize;
        let original = parse(path, &svg(10));
        assert_eq!(picture_size(&original), Some((side, side)));
        let edited = keep_last(Some(&original), parse(path, &svg(20)));
        assert_eq!(picture_size(&edited), Some((side, side / 2)));
        let broken = keep_last(Some(&edited), parse(path, "<svg"));
        assert_eq!(picture_size(&broken), Some((side, side / 2)));
        assert!(matches!(&broken, PreviewContent::Svg(svg) if svg.error.is_some()));
        let fixed = keep_last(Some(&broken), parse(path, &svg(10)));
        assert!(matches!(&fixed, PreviewContent::Svg(svg) if svg.error.is_none()));
    }

    #[test]
    fn lone_carriage_return_ends_a_row() {
        let columns = measure("a,b\rcccccccc,dddddddd");
        assert_eq!(columns.widths, [8, 8]);
        let columns = measure("aaaa,b\r\nc,dddd\r\n");
        assert_eq!(columns.widths, [4, 4]);
    }
}
