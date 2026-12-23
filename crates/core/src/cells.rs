//! Ширина текста в ячейках моноширинной сетки и границы графем. Графема - одна позиция
//! курсора: широкая (East Asian Wide и Fullwidth, эмодзи и их последовательности) занимает две
//! ячейки, нулевой ширины (комбинирующий символ без основы) - ноль, таб тянется до ячейки, кратной
//! ширине таба, остальное - одна ячейка.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Ширина таба в ячейках там, где её не задаёт файл: в подписях, подсказках и по умолчанию.
pub const TAB_WIDTH: usize = 4;

/// Графема текста и её место.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grapheme<'a> {
    pub text: &'a str,
    /// Номера байта и символа, с которых графема начинается в тексте.
    pub byte: usize,
    pub column: usize,
    /// Ячейка, с которой графема начинается, и ячейка сразу за ней.
    pub cell: usize,
    pub end: usize,
}

impl Grapheme<'_> {
    /// Номер символа сразу за графемой.
    pub fn next(&self) -> usize {
        self.column + self.text.chars().count()
    }
}

/// Ячейка за графемой `grapheme`, начатой в ячейке `cell`. Графема, кроме таба, занимает не больше
/// двух ячеек: на это рассчитывают оценки "строка заведомо помещается".
pub fn cell_after(grapheme: &str, cell: usize, tab_width: usize) -> usize {
    match grapheme.as_bytes() {
        b"\t" => (cell / tab_width + 1) * tab_width,
        [_] => cell + 1,
        _ => cell + grapheme.width().min(2),
    }
}

/// Графемы текста `text` по порядку; первая начинается в ячейке `cell`. Текст из ASCII проходится
/// по байтам: в строке без перевода строки каждый его байт - отдельная графема.
pub fn graphemes(text: &str, cell: usize, tab_width: usize) -> impl Iterator<Item = Grapheme<'_>> {
    let is_ascii = text.is_ascii();
    let ascii_graphemes = (is_ascii
        .then(|| (0..text.len()).map(move |byte| (byte, &text[byte..byte + 1]))))
    .into_iter();
    let unicode_graphemes = (!is_ascii).then(|| text.grapheme_indices(true)).into_iter();
    let mut next_start = (0, cell);
    (ascii_graphemes.flatten().chain(unicode_graphemes.flatten())).map(
        move |(byte, grapheme_text)| {
            let (column, cell) = next_start;
            let end = cell_after(grapheme_text, cell, tab_width);
            let grapheme = Grapheme {
                text: grapheme_text,
                byte,
                column,
                cell,
                end,
            };
            next_start = (grapheme.next(), end);

            grapheme
        },
    )
}

/// Ячейка за текстом `text`, начатым в ячейке `cell`.
pub fn advance(text: &str, cell: usize, tab_width: usize) -> usize {
    if let Some(count) = count_single_cells(text) {
        return cell + count;
    }

    graphemes(text, cell, tab_width)
        .last()
        .map_or(cell, |grapheme| grapheme.end)
}

/// Число символов текста `text`, если каждый из них заведомо отдельная графема в одну ячейку:
/// ASCII без табов или печатный ASCII вместе с буквами U+0400-U+047F.
pub(crate) fn count_single_cells(text: &str) -> Option<usize> {
    count_printable(text.as_bytes())
        .or_else(|| (text.is_ascii() && !text.contains('\t')).then_some(text.len()))
}

/// Байтов в блоке `count_printable`: число символов блока помещается в `u8`.
const BLOCK_SIZE: usize = 128;

/// Число символов, если в тексте только печатный ASCII и буквы U+0400-U+047F: ровно те символы
/// UTF-8, что начинаются с байта D0 или D1. Начало видимой части длинной строки ищется на каждый её
/// показ, поэтому байты проверяются и считаются за один проход без ветвлений и блоками: так
/// компилятор обрабатывает их по многу сразу.
fn count_printable(bytes: &[u8]) -> Option<usize> {
    let mut total = 0;
    for block in bytes.chunks(BLOCK_SIZE) {
        let (mut count, mut has_other) = (0_u8, 0_u8);
        for &byte in block {
            let is_continuation = byte & 0xc0 == 0x80;
            let is_allowed =
                (byte.wrapping_sub(b' ') <= b'~' - b' ') | (byte & 0xfe == 0xd0) | is_continuation;
            has_other |= u8::from(!is_allowed);
            count += u8::from(!is_continuation);
        }
        if has_other != 0 {
            return None;
        }
        total += usize::from(count);
    }

    Some(total)
}

/// Находит первый символ, который начинается в ячейке не левее `cell`, и возвращает его номер и
/// ячейку. Если такого нет - число символов текста и ячейку за последним из них. Текст приходит
/// кусками `chunks`.
// Графема на стыке кусков ropey (~1 КБ) делится надвое. Если это станет видно, строку придётся
// собирать целиком.
pub fn column_at_cell<'a>(
    chunks: impl Iterator<Item = &'a str>,
    cell: usize,
    tab_width: usize,
) -> (usize, usize) {
    let mut end = (0, 0);
    for chunk in chunks {
        if end.1 >= cell {
            break;
        }
        // Место в длинной строке ищется на каждый её показ, а разбор на графемы на порядок дольше.
        if let Some(count) = count_single_cells(chunk) {
            let step = count.min(cell - end.1);
            end = (end.0 + step, end.1 + step);
            continue;
        }
        let chunk_start = end.0;
        for grapheme in graphemes(chunk, end.1, tab_width) {
            if grapheme.cell >= cell {
                return (chunk_start + grapheme.column, grapheme.cell);
            }
            end = (chunk_start + grapheme.next(), grapheme.end);
        }
    }

    end
}

/// Ближайшая к символу `column` граница графем текста `text`: сам `column`, если он на границе,
/// иначе начало его графемы, а при `forward` - её конец. За концом текста - конец текста.
pub fn boundary(text: &str, column: usize, forward: bool) -> usize {
    let mut start = 0;
    for grapheme in text.graphemes(true) {
        let end = start + grapheme.chars().count();
        if end > column {
            return match start == column || !forward {
                true => start,
                false => end,
            };
        }
        start = end;
    }

    start
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ячейки начала графем и ячейка за текстом.
    fn cells(text: &str) -> Vec<usize> {
        let graphemes: Vec<Grapheme> = graphemes(text, 0, TAB_WIDTH).collect();

        (graphemes.iter().map(|grapheme| grapheme.cell))
            .chain([advance(text, 0, TAB_WIDTH)])
            .collect()
    }

    #[test]
    fn wide_signs_take_two_cells_and_marks_none() {
        assert_eq!(cells("a漢b"), [0, 1, 3, 4]);
        assert_eq!(cells("🙂x"), [0, 2, 3]);
        // Основа с комбинирующим ударением - одна графема в одну ячейку.
        assert_eq!(cells("e\u{301}x"), [0, 1, 2]);
        assert_eq!(cells("\u{301}x"), [0, 0, 1]);
        assert_eq!(cells("a\tb"), [0, 1, 4, 5]);
        assert_eq!(cells("漢\tb"), [0, 2, 4, 5]);
    }

    #[test]
    fn tab_reaches_the_next_multiple_of_its_width() {
        let cells = |tab_width| -> Vec<usize> {
            let graphemes = graphemes("\ta\tb", 0, tab_width);

            graphemes.map(|grapheme| grapheme.cell).collect()
        };
        assert_eq!(cells(2), [0, 2, 3, 4]);
        assert_eq!(cells(4), [0, 4, 5, 8]);
        assert_eq!(cells(8), [0, 8, 9, 16]);
        assert_eq!(advance("漢\t", 0, 8), 8);
        assert_eq!(column_at_cell(["\t\tx"].into_iter(), 9, 8), (2, 16));
    }

    #[test]
    fn emoji_sequences_are_one_sign_of_two_cells() {
        let family = "👨\u{200d}👩\u{200d}👧";
        let thumb = "👍\u{1f3fd}";
        let flag = "\u{1f1fa}\u{1f1ff}";
        let heart = "\u{2764}\u{fe0f}";
        for emoji in [family, thumb, flag, heart] {
            let text = format!("{emoji}x");
            let graphemes: Vec<Grapheme> = graphemes(&text, 0, TAB_WIDTH).collect();
            assert_eq!(graphemes.len(), 2, "{emoji:?}");
            assert_eq!(
                (graphemes[0].end, graphemes[1].column),
                (2, emoji.chars().count())
            );
        }
    }

    #[test]
    fn seek_lands_on_the_sign_start_not_inside_it() {
        assert_eq!(column_at_cell(["a漢b"].into_iter(), 2, TAB_WIDTH), (2, 3));
        assert_eq!(
            column_at_cell(["a", "漢b"].into_iter(), 1, TAB_WIDTH),
            (1, 1)
        );
        assert_eq!(
            column_at_cell(["e\u{301}x"].into_iter(), 1, TAB_WIDTH),
            (2, 1)
        );
        assert_eq!(column_at_cell(["ab"].into_iter(), 9, TAB_WIDTH), (2, 2));
    }

    #[test]
    fn counted_text_has_the_cells_of_its_graphemes() {
        for text in [
            "let x; // Ёж",
            "е\u{301}ж",
            "漢 да",
            "й\tй",
            "а\u{0}б",
            "№ «а»",
        ] {
            let last = graphemes(text, 0, TAB_WIDTH).last().unwrap();
            assert_eq!(advance(text, 0, TAB_WIDTH), last.end, "{text:?}");
            let found = column_at_cell([text].into_iter(), usize::MAX, TAB_WIDTH);
            assert_eq!(found, (last.next(), last.end), "{text:?}");
        }
    }

    #[test]
    fn cyrillic_letters_are_counted_as_single_cells() {
        for letter in '\u{400}'..='\u{47f}' {
            let text = format!("{letter}x{letter}");
            assert_eq!(count_single_cells(&text), Some(3), "{letter:?}");
            assert_eq!(
                graphemes(&text, 0, TAB_WIDTH).last().unwrap().end,
                3,
                "{letter:?}"
            );
        }
        assert_eq!(count_single_cells("а\u{483}"), None);
    }

    #[test]
    fn boundaries_skip_the_inside_of_a_sign() {
        let text = "a👍\u{1f3fd}b";
        assert_eq!(boundary(text, 2, false), 1);
        assert_eq!(boundary(text, 2, true), 3);
        assert_eq!(boundary(text, 1, true), 1);
        assert_eq!(boundary(text, 9, false), 4);
    }
}
