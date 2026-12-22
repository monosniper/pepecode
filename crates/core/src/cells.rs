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
    /// Байт и символ начала от начала текста.
    pub byte: usize,
    pub column: usize,
    /// Ячейка начала и ячейка за графемой.
    pub cell: usize,
    pub end: usize,
}

impl Grapheme<'_> {
    /// Символ за графемой.
    pub fn next(&self) -> usize {
        self.column + self.text.chars().count()
    }
}

/// Ячейка за графемой `sign`, начатой в ячейке `cell`. Графема не шире двух ячеек: на этом
/// стоят оценки "строка заведомо помещается".
pub fn cell_after(sign: &str, cell: usize) -> usize {
    match sign.as_bytes() {
        b"\t" => (cell / TAB_WIDTH + 1) * TAB_WIDTH,
        [_] => cell + 1,
        _ => cell + sign.width().min(2),
    }
}

/// Графемы текста `text` по порядку, первая - с ячейки `cell`. Текст из ASCII проходится по
/// байтам: в строке без перевода строки графема ASCII - байт.
pub fn graphemes(text: &str, cell: usize) -> impl Iterator<Item = Grapheme<'_>> {
    let ascii = text.is_ascii();
    let bytes = (ascii.then(|| (0..text.len()).map(move |at| (at, &text[at..at + 1])))).into_iter();
    let signs = (!ascii).then(|| text.grapheme_indices(true)).into_iter();
    let mut at = (0, cell);
    (bytes.flatten().chain(signs.flatten())).map(move |(byte, sign)| {
        let (column, cell) = at;
        let end = cell_after(sign, cell);
        let next = Grapheme {
            text: sign,
            byte,
            column,
            cell,
            end,
        };
        at = (next.next(), end);

        next
    })
}

/// Ячейка за текстом `text`, начатым в ячейке `cell`.
pub fn advance(text: &str, cell: usize) -> usize {
    if let Some(count) = count_single_cells(text) {
        return cell + count;
    }

    graphemes(text, cell).last().map_or(cell, |sign| sign.end)
}

/// Число символов текста `text`, если каждый из них заведомо отдельная графема в одну ячейку:
/// ASCII без табов или печатный ASCII вместе с буквами U+0400-U+047F.
fn count_single_cells(text: &str) -> Option<usize> {
    if text.is_ascii() {
        return (!text.contains('\t')).then_some(text.len());
    }
    // Буквы U+0400-U+047F - ровно те символы UTF-8, что начинаются с байта D0 или D1. Проверка по
    // байтам без ветвлений векторизуется, а по символам - нет.
    let is_continuation = |byte: u8| byte & 0xc0 == 0x80;
    let is_allowed = |byte: u8| matches!(byte, b' '..=b'~' | 0xd0 | 0xd1) || is_continuation(byte);
    let all_allowed = (text.bytes()).fold(true, |all, byte| all & is_allowed(byte));

    all_allowed.then(|| text.bytes().filter(|&byte| !is_continuation(byte)).count())
}

/// Номер первого символа текста из кусков `chunks`, который начинается в ячейке не левее
/// `cell`, и его ячейка; если такого нет - число символов и ячейка за последним из них.
// Ограничение: графема на стыке кусков ropey (~1 КБ) делится надвое; целая строка вместо кусков,
// если это станет видно.
pub fn column_at_cell<'a>(chunks: impl Iterator<Item = &'a str>, cell: usize) -> (usize, usize) {
    let mut at = (0, 0);
    for chunk in chunks {
        if at.1 >= cell {
            break;
        }
        // Место в длинной строке ищется на каждый её показ, а разбор на графемы на порядок дольше.
        if let Some(count) = count_single_cells(chunk) {
            let step = count.min(cell - at.1);
            at = (at.0 + step, at.1 + step);
            continue;
        }
        let base = at.0;
        for sign in graphemes(chunk, at.1) {
            if sign.cell >= cell {
                return (base + sign.column, sign.cell);
            }
            at = (base + sign.next(), sign.end);
        }
    }

    at
}

/// Граница графем у символа `column` текста `text`: сам `column`, если он на границе, иначе
/// начало его графемы (`forward` - конец); за концом текста - конец текста.
pub fn boundary(text: &str, column: usize, forward: bool) -> usize {
    let mut at = 0;
    for sign in text.graphemes(true) {
        let next = at + sign.chars().count();
        if next > column {
            return match at == column || !forward {
                true => at,
                false => next,
            };
        }
        at = next;
    }

    at
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ячейки начала графем и ячейка за текстом.
    fn cells(text: &str) -> Vec<usize> {
        let signs: Vec<Grapheme> = graphemes(text, 0).collect();

        (signs.iter().map(|sign| sign.cell))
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
        for sign in [family, thumb, flag, heart] {
            let text = format!("{sign}x");
            let signs: Vec<Grapheme> = graphemes(&text, 0).collect();
            assert_eq!(signs.len(), 2, "{sign:?}");
            assert_eq!((signs[0].end, signs[1].column), (2, sign.chars().count()));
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
    fn counted_text_has_the_cells_of_its_graphemes() {
        for text in [
            "let x; // Ёж",
            "е\u{301}ж",
            "漢 да",
            "й\tй",
            "а\u{0}б",
            "№ «а»",
        ] {
            let last = graphemes(text, 0).last().unwrap();
            assert_eq!(advance(text, 0), last.end, "{text:?}");
            let found = column_at_cell([text].into_iter(), usize::MAX);
            assert_eq!(found, (last.next(), last.end), "{text:?}");
        }
    }

    #[test]
    fn cyrillic_letters_are_counted_as_single_cells() {
        for letter in '\u{400}'..='\u{47f}' {
            let text = format!("{letter}x{letter}");
            assert_eq!(count_single_cells(&text), Some(3), "{letter:?}");
            assert_eq!(graphemes(&text, 0).last().unwrap().end, 3, "{letter:?}");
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
