//! Ширина текста в ячейках моноширинной сетки и границы графем. Графема - одна позиция
//! курсора: широкая (East Asian Wide и Fullwidth, эмодзи и их последовательности) занимает две
//! ячейки, нулевой ширины (комбинирующий символ без основы) - ноль, таб тянется до ячейки, кратной
//! `TAB_WIDTH`, остальное - одна ячейка.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Ширина таба в ячейках: таб тянется до ячейки, кратной ей.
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

/// Ячейка за графемой `grapheme`, начатой в ячейке `cell`. Графема занимает не больше двух ячеек:
/// на это рассчитывают оценки "строка заведомо помещается".
pub fn cell_after(grapheme: &str, cell: usize) -> usize {
    match grapheme.as_bytes() {
        b"\t" => (cell / TAB_WIDTH + 1) * TAB_WIDTH,
        [_] => cell + 1,
        _ => cell + grapheme.width().min(2),
    }
}

/// Графемы текста `text` по порядку; первая начинается в ячейке `cell`. Текст из ASCII проходится
/// по байтам: в строке без перевода строки каждый его байт - отдельная графема.
pub fn graphemes(text: &str, cell: usize) -> impl Iterator<Item = Grapheme<'_>> {
    let is_ascii = text.is_ascii();
    let ascii_graphemes = (is_ascii
        .then(|| (0..text.len()).map(move |byte| (byte, &text[byte..byte + 1]))))
    .into_iter();
    let unicode_graphemes = (!is_ascii).then(|| text.grapheme_indices(true)).into_iter();
    let mut next_start = (0, cell);
    (ascii_graphemes.flatten().chain(unicode_graphemes.flatten())).map(
        move |(byte, grapheme_text)| {
            let (column, cell) = next_start;
            let end = cell_after(grapheme_text, cell);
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
pub fn advance(text: &str, cell: usize) -> usize {
    if text.is_ascii() && !text.contains('\t') {
        return cell + text.len();
    }

    graphemes(text, cell)
        .last()
        .map_or(cell, |grapheme| grapheme.end)
}

/// Находит первый символ, который начинается в ячейке не левее `cell`, и возвращает его номер и
/// ячейку. Если такого нет - число символов текста и ячейку за последним из них. Текст приходит
/// кусками `chunks`.
// Графема на стыке кусков ropey (~1 КБ) делится надвое. Если это станет видно, строку придётся
// собирать целиком.
pub fn column_at_cell<'a>(chunks: impl Iterator<Item = &'a str>, cell: usize) -> (usize, usize) {
    let mut end = (0, 0);
    for chunk in chunks {
        if end.1 >= cell {
            break;
        }
        // В куске из ASCII без табов каждый байт - символ в одну ячейку, шагать по графемам не
        // нужно.
        if chunk.is_ascii() && !chunk.contains('\t') {
            let step = chunk.len().min(cell - end.1);
            end = (end.0 + step, end.1 + step);
            continue;
        }
        let chunk_start = end.0;
        for grapheme in graphemes(chunk, end.1) {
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
        let graphemes: Vec<Grapheme> = graphemes(text, 0).collect();

        (graphemes.iter().map(|grapheme| grapheme.cell))
            .chain([advance(text, 0)])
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
    fn emoji_sequences_are_one_sign_of_two_cells() {
        let family = "👨\u{200d}👩\u{200d}👧";
        let thumb = "👍\u{1f3fd}";
        let flag = "\u{1f1fa}\u{1f1ff}";
        let heart = "\u{2764}\u{fe0f}";
        for emoji in [family, thumb, flag, heart] {
            let text = format!("{emoji}x");
            let graphemes: Vec<Grapheme> = graphemes(&text, 0).collect();
            assert_eq!(graphemes.len(), 2, "{emoji:?}");
            assert_eq!(
                (graphemes[0].end, graphemes[1].column),
                (2, emoji.chars().count())
            );
        }
    }

    #[test]
    fn seek_lands_on_the_sign_start_not_inside_it() {
        assert_eq!(column_at_cell(["a漢b"].into_iter(), 2), (2, 3));
        assert_eq!(column_at_cell(["a", "漢b"].into_iter(), 1), (1, 1));
        assert_eq!(column_at_cell(["e\u{301}x"].into_iter(), 1), (2, 1));
        assert_eq!(column_at_cell(["ab"].into_iter(), 9), (2, 2));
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
