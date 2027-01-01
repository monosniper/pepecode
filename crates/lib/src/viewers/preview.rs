//! Разбирает текст для предпросмотра справа: Markdown - в блоки документа, CSV и TSV - в разметку
//! таблицы, SVG - в растр. Работает в потоке разбора `Preview`, отрисовка берёт готовое. Состояния
//! у модуля нет.

use std::{path::Path, sync::Arc};

use pepe_ui::table::{CellReader, SEPARATORS, Sign, width};
pub use pepe_ui::table::{NARROW, TableColumns, cells};

use crate::{
    markdown::{self, Block},
    text::Phrase,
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
                error: Some(error.full_text()),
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
/// Наибольшая ширина колонки в клетках.
const MAX_COLUMN_WIDTH: usize = 40;

/// Разметка таблицы из текста `text`: разделитель определяется по первой строке, ширины колонок -
/// по первым `SAMPLED_LINES` строкам, а ячейки из нескольких строк ищутся во всех. Вызывать не из
/// UI-потока.
pub fn measure(text: &str) -> TableColumns {
    let lines: Vec<&str> = (crate::lang::syntax::lines(text.as_bytes()))
        .map(|range| &text[range])
        .collect();
    let separator = separator(lines.first().copied().unwrap_or_default());
    let continued_columns = continued_cells(&lines, separator);
    let mut widths: Vec<usize> = Vec::new();
    let mut continuations = continued_columns.iter().peekable();
    for (index, line) in lines.iter().take(SAMPLED_LINES).enumerate() {
        let continued_column = continuations.next_if(|(line, _)| *line == index);
        let line_cells = cells(line, separator, continued_column.map(|(_, column)| *column));
        for (column, cell) in line_cells.iter().enumerate() {
            let cell_width = width(cell).clamp(NARROW, MAX_COLUMN_WIDTH);
            match widths.get_mut(column) {
                Some(width) => *width = (*width).max(cell_width),
                None => widths.push(cell_width),
            }
        }
    }

    TableColumns {
        separator,
        widths,
        continued_columns,
    }
}

/// Строки, которые начинаются внутри ячейки в кавычках, и колонка этой ячейки. Кавычка, которую
/// дальше ничто не закрывает, действует только до конца своей строки.
fn continued_cells(lines: &[&str], separator: char) -> Vec<(usize, usize)> {
    let separators = [separator];
    let mut continued_columns = Vec::new();
    let mut open_column: Option<usize> = None;
    for (index, line) in lines.iter().enumerate() {
        if let Some(column) = open_column {
            continued_columns.push((index, column));
        } else if !line.contains('"') {
            continue;
        }
        let is_continued = open_column.is_some();
        let mut reader = CellReader::new(&separators, is_continued);
        let separator_count = (reader.signs(line))
            .filter(|(_, sign)| *sign == Sign::Separator)
            .count();
        let last_column = open_column.unwrap_or(0) + separator_count;
        // Внутри найденной ячейки её конец уже известен.
        let is_inside = is_continued && separator_count == 0;
        let goes_on = reader.is_quoted && (is_inside || is_closed(&lines[index + 1..], separator));
        open_column = goes_on.then_some(last_column);
    }

    continued_columns
}

/// Закрывается ли в строках `lines` кавычка, открытая перед ними: за закрывающей стоит разделитель
/// или конец строки.
fn is_closed(lines: &[&str], separator: char) -> bool {
    for line in lines.iter().filter(|line| line.contains('"')) {
        let separators = [separator];
        let mut reader = CellReader::new(&separators, true);
        let mut signs = line.chars().peekable();
        while let Some(sign) = signs.next() {
            reader.next(sign, signs.peek().copied());
            if !reader.is_quoted {
                return signs.peek().is_none_or(|next| *next == separator);
            }
        }
    }

    false
}

/// Таблица ли файл, то есть CSV или TSV; судит по расширению.
pub fn is_table(path: &Path) -> bool {
    (path.extension().and_then(|extension| extension.to_str()))
        .is_some_and(|extension| ["csv", "tsv"].contains(&extension.to_ascii_lowercase().as_str()))
}

/// Разделитель колонок: тот из символов `,`, `;`, табуляции и `|`, который чаще встречается в
/// строке вне кавычек, а из встреченных поровну - первый по этому порядку.
fn separator(line: &str) -> char {
    let separators: Vec<char> = (CellReader::new(&SEPARATORS, false).signs(line))
        .filter(|(_, kind)| *kind == Sign::Separator)
        .map(|(sign, _)| sign)
        .collect();
    let count_unquoted = |sign: char| {
        separators
            .iter()
            .filter(|separator| **separator == sign)
            .count()
    };

    (SEPARATORS.into_iter().rev())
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
            cells("a,\"b,c\",\"d \"\"e\"\"\"", ',', None),
            ["a", "b,c", "d \"e\""]
        );
        assert_eq!(separator("id;name;\"x,y\""), ';');
        assert_eq!(cells("5\" труба,10", ',', None), ["5\" труба", "10"]);
        assert_eq!(cells("a, \"b,c\"", ',', None), ["a", " b,c"]);
        assert_eq!(cells("b\",c", ',', Some(1)), ["", "b", "c"]);
        assert_eq!(separator("a;\"x,y,z\""), ';');
        assert_eq!(separator("a\tb\tc"), '\t');
        assert_eq!(separator("одно"), ',');
        assert_eq!(separator("name,price|usd"), ',');
        assert_eq!(separator("a|b\tc"), '\t');
    }

    #[test]
    fn widths_are_measured_by_the_longest_cell() {
        let columns = measure("id;имя;сумма\n1;\"Иванов; И.\";10.5\n2;Петров;7\n\n3\n");
        assert_eq!(columns.separator, ';');
        assert_eq!(columns.widths, [3, 10, 5]);
    }

    #[test]
    fn wide_letters_take_two_cells() {
        assert_eq!(measure("漢字漢字,a\n").widths, [8, NARROW]);
    }

    #[test]
    fn quoted_cell_goes_on_to_the_next_lines() {
        let columns = measure("a,b,c\n1,\"x,\ny \"\"z\"\"\n\nw\",\"2\n3\"\n4,5,6\n");
        assert_eq!(columns.continued_columns, [(2, 1), (3, 1), (4, 1), (5, 2)]);
        // Незакрытая кавычка не склеивает остаток файла.
        assert_eq!(measure("a,b\n\"x,1\n2,3\n").continued_columns, []);
        assert_eq!(measure("a,b\n\"x,1\n\"y\",3\n").continued_columns, []);
        assert_eq!(measure("a,b\n5\" x,1\n6\" y,2\n").continued_columns, []);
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
