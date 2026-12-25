//! Ширина текста в ячейках моноширинной сетки и границы графем. Графема - одна позиция
//! курсора: широкая (East Asian Wide и Fullwidth, эмодзи и их последовательности) занимает две
//! ячейки, нулевой ширины (комбинирующий символ без основы) - ноль, таб тянется до ячейки, кратной
//! ширине таба, остальное - одна ячейка.

use std::borrow::Cow;

use unicode_segmentation::{GraphemeIndices, UnicodeSegmentation};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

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
        let count = match self.text.as_bytes() {
            [_] | [0xc0..=0xff, _] => 1,
            _ => self.text.chars().count(),
        };

        self.column + count
    }

    /// Номера невидимых символов графемы. После знака не из ASCII соединитель, выбор вида и метки
    /// флага - часть самого знака: в эмодзи и слогах хинди они не скрыты.
    pub fn invisible_columns(&self) -> impl Iterator<Item = usize> {
        let is_sign = self
            .text
            .chars()
            .next()
            .is_some_and(|ch| !ch.is_ascii() && !is_invisible(ch));

        (self.text.chars().enumerate())
            .filter(move |&(_, ch)| !is_sign && is_invisible(ch))
            .map(|(index, _)| self.column + index)
    }
}

/// Ячейка за графемой `grapheme`, начатой в ячейке `cell`. Графема, кроме таба, занимает не больше
/// двух ячеек: на это рассчитывают оценки "строка заведомо помещается".
pub fn cell_after(grapheme: &str, cell: usize, tab_width: usize) -> usize {
    match grapheme.as_bytes() {
        b"\t" => (cell / tab_width + 1) * tab_width,
        [_] => cell + 1,
        // Буквы двух байт, которые `is_letter_cell`.
        [0xd0 | 0xd1, _] | [0xd7, 0x90..=0xaa] | [0xd8, 0xa0..=0xbf] | [0xd9, 0x80..=0x8a] => {
            cell + 1
        }
        _ => cell + grapheme.width().min(2),
    }
}

/// Графемы текста `text` по порядку; первая начинается в ячейке `cell`. Текст из ASCII проходится
/// по байтам: в строке без перевода строки каждый его байт - отдельная графема. В прочем тексте
/// границы ищутся только вокруг символов, которые не `is_letter_cell`.
pub fn graphemes(text: &str, cell: usize, tab_width: usize) -> impl Iterator<Item = Grapheme<'_>> {
    let is_ascii = text.is_ascii();
    let mut segments = unicode_graphemes(text);
    let (mut byte, mut column, mut cell) = (0, 0, cell);
    std::iter::from_fn(move || {
        let grapheme_text = match is_ascii {
            true => text.get(byte..byte + 1)?,
            false => segments.next()?.1,
        };
        let grapheme = Grapheme {
            text: grapheme_text,
            byte,
            column,
            cell,
            end: cell_after(grapheme_text, cell, tab_width),
        };
        byte += grapheme_text.len();
        (column, cell) = (grapheme.next(), grapheme.end);

        Some(grapheme)
    })
}

/// Графемы текста `text` и байты, с которых они начинаются.
fn unicode_graphemes(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut next_byte = 0;
    // Начало куска, границы в котором ищет `unicode_segmentation`.
    let mut piece: Option<(usize, GraphemeIndices)> = None;
    std::iter::from_fn(move || {
        if let Some((start, graphemes)) = &mut piece {
            if let Some((byte, grapheme)) = graphemes.next() {
                return Some((*start + byte, grapheme));
            }
            piece = None;
        }
        let start = next_byte;
        if let Some(size) = single_letter_size(&text.as_bytes()[start..]) {
            next_byte += size;
            return Some((start, &text[start..next_byte]));
        }
        next_byte = segmented_end(text, start);
        let mut graphemes = text[start..next_byte].grapheme_indices(true);
        let (_, first) = graphemes.next()?;
        piece = Some((start, graphemes));

        Some((start, first))
    })
}

/// Сколько байт в первом символе, если он `is_letter_cell` и за ним такой же или конец текста: это
/// отдельная графема.
pub(crate) fn single_letter_size(bytes: &[u8]) -> Option<usize> {
    let size = letter_cell_size(bytes)?;
    let rest = &bytes[size..];

    (rest.is_empty() || letter_cell_size(rest).is_some()).then_some(size)
}

/// Конец куска, который начинается с байта `start` и делится на графемы сам по себе: он кончается
/// первой после других символов буквой, за которой стоит ещё одна.
pub(crate) fn segmented_end(text: &str, start: usize) -> usize {
    let mut end = start;
    let mut chars = text[start..].chars();
    // Первый символ в кусок входит, даже если он буква: к нему относится следующий.
    end += chars.next().map_or(0, char::len_utf8);
    for ch in chars {
        let is_last = single_letter_size(&text.as_bytes()[end..]).is_some();
        end += ch.len_utf8();
        if is_last {
            break;
        }
    }

    end
}

/// Символ, которого не видно, хотя в тексте он есть: место нулевой ширины или управляющий
/// направлением. Соединители U+200C и U+200D сюда входят, но в эмодзи и слогах они на своём месте,
/// см. `Grapheme::invisible_columns`.
pub fn is_invisible(ch: char) -> bool {
    matches!(ch,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
        | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// Кончаются ли символы текста раньше U+0580: это латиница, кириллица, греческий. Ни письма справа
/// налево, ни почти всех невидимых символов в нём нет. Спрашивается о каждой видимой строке на
/// каждый кадр, поэтому сверяются байты: компилятор обрабатывает их по многу сразу.
pub(crate) fn is_simple_script(text: &str) -> bool {
    const FIRST_LEAD_BYTE: u8 = 0xd6;

    (text.as_bytes().chunks(BLOCK_SIZE)).all(|block| {
        block.iter().fold(true, |is_simple, &byte| {
            is_simple & (byte < FIRST_LEAD_BYTE)
        })
    })
}

/// Есть ли в тексте невидимые символы, хотя бы и на своём месте в эмодзи и слогах.
pub fn has_invisible(text: &str) -> bool {
    match is_simple_script(text) {
        // Здесь их два: мягкий перенос и соединитель графем.
        true => !text.is_ascii() && (text.contains('\u{ad}') || text.contains('\u{34f}')),
        false => has_invisible_sign(text),
    }
}

/// Ищет `is_invisible` только в блоках, где есть первый байт такого символа. Спрашивается о каждой
/// видимой строке на каждый кадр, поэтому блок проверяется без ветвлений.
fn has_invisible_sign(text: &str) -> bool {
    let bytes = text.as_bytes();
    let is_possible = |byte: u8, next: u8| {
        let is_lead = (byte == 0xc2) | (byte == 0xcd) | (byte == 0xef) | (byte == 0xf3);

        // U+061C стоит среди арабских букв: они начинаются с того же байта.
        is_lead | (byte.wrapping_sub(0xe1) <= 2) | ((byte == 0xd8) & (next == 0x9c))
    };
    let next_bytes = bytes.get(1..).unwrap_or_default();
    (bytes
        .chunks(BLOCK_SIZE)
        .zip(next_bytes.chunks(BLOCK_SIZE))
        .enumerate())
    .any(|(index, (block, next_block))| {
        let pairs = || block.iter().zip(next_block);
        let has_possible = pairs().fold(false, |has_candidate, (&byte, &next)| {
            has_candidate | is_possible(byte, next)
        });
        let is_invisible_at = |byte: usize| {
            let ch = text[index * BLOCK_SIZE + byte..].chars().next();

            ch.is_some_and(is_invisible)
        };

        has_possible
            && (pairs().enumerate())
                .filter(|&(_, (&byte, &next))| is_possible(byte, next))
                .any(|(byte, _)| is_invisible_at(byte))
    })
}

/// Показывается ли графема цветным рисунком: эмодзи, флаг или знак, которому это велит U+FE0F.
pub fn is_emoji(grapheme: &str) -> bool {
    let mut chars = grapheme.chars();
    let is_emoji_block = |ch| {
        matches!(ch, '\u{1f1e6}'..='\u{1f1ff}')
            || matches!(ch, '\u{2300}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}')
                && ch.width() == Some(2)
    };

    !grapheme.contains('\u{fe0e}')
        && (grapheme.contains('\u{fe0f}') || chars.next().is_some_and(is_emoji_block))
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
/// ASCII без табов или символы, которые `is_letter_cell`.
pub(crate) fn count_single_cells(text: &str) -> Option<usize> {
    count_printable(text.as_bytes())
        .or_else(|| (text.is_ascii() && !text.contains('\t')).then_some(text.len()))
        .or_else(|| count_letters(text.as_bytes()))
}

/// Число символов, если все они - `is_letter_cell`.
fn count_letters(mut bytes: &[u8]) -> Option<usize> {
    let mut count = 0;
    while !bytes.is_empty() {
        bytes = &bytes[letter_cell_size(bytes)?..];
        count += 1;
    }

    Some(count)
}

/// Графема длиннее стольких байт всё-таки делится на стыке кусков: иначе строка из одних
/// комбинирующих символов собиралась бы целиком.
const MAX_JOINED_SIZE: usize = 4096;

/// Куски строки `chunks`, поделённые заново так, что каждая графема лежит в одном куске целиком.
/// По кускам `Rope` строку надо проходить только через них.
pub fn whole_graphemes<'a>(
    chunks: impl Iterator<Item = &'a str>,
) -> impl Iterator<Item = Cow<'a, str>> {
    let mut chunks = chunks.filter(|chunk| !chunk.is_empty()).peekable();
    // Последняя графема пройденного: в следующем куске она может продолжиться.
    let mut unfinished = String::new();
    std::iter::from_fn(move || {
        loop {
            let chunk = chunks.next()?;
            let next_char = chunks.peek().and_then(|next| next.chars().next());
            let mut piece = match unfinished.is_empty() {
                true => Cow::Borrowed(chunk),
                false => Cow::Owned(std::mem::take(&mut unfinished) + chunk),
            };
            let last_char = chunk.chars().next_back();
            let is_whole =
                next_char.is_none_or(is_letter_cell) && last_char.is_some_and(is_letter_cell);
            if next_char.is_none() || is_whole {
                return Some(piece);
            }
            let last_start = piece
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(byte, _)| byte);
            if last_start == 0 && piece.len() > MAX_JOINED_SIZE {
                return Some(piece);
            }
            match &mut piece {
                Cow::Borrowed(text) => {
                    unfinished.push_str(&text[last_start..]);
                    *text = &text[..last_start];
                }
                Cow::Owned(text) => unfinished = text.split_off(last_start),
            }
            if !piece.is_empty() {
                return Some(piece);
            }
        }
    })
}

/// Сколько байт в символе, с которого начинается `bytes`, если он из тех, что занимают одну ячейку
/// и между которыми всегда граница графем: печатный ASCII и буквы кириллицы (U+0400-U+047F), иврита
/// (U+05D0-U+05EA) и арабского (U+0620-U+064A).
fn letter_cell_size(bytes: &[u8]) -> Option<usize> {
    match bytes {
        [b' '..=b'~', ..] => Some(1),
        [0xd0 | 0xd1, _, ..]
        | [0xd7, 0x90..=0xaa, ..]
        | [0xd8, 0xa0..=0xbf, ..]
        | [0xd9, 0x80..=0x8a, ..] => Some(2),
        _ => None,
    }
}

fn is_letter_cell(ch: char) -> bool {
    letter_cell_size(ch.encode_utf8(&mut [0; 4]).as_bytes()).is_some()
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
pub fn column_at_cell<'a>(
    chunks: impl Iterator<Item = &'a str>,
    cell: usize,
    tab_width: usize,
) -> (usize, usize) {
    let mut end = (0, 0);
    for chunk in whole_graphemes(chunks) {
        if end.1 >= cell {
            break;
        }
        // Место в длинной строке ищется на каждый её показ, а разбор на графемы на порядок дольше.
        if let Some(count) = count_single_cells(&chunk) {
            let step = count.min(cell - end.1);
            end = (end.0 + step, end.1 + step);
            continue;
        }
        let chunk_start = end.0;
        for grapheme in graphemes(&chunk, end.1, tab_width) {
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

    #[test]
    fn letters_and_marks_are_divided_as_by_the_segmentation() {
        let signs = [
            "a",
            "ж",
            "א",
            "ש",
            "ب",
            "ـ",
            " ",
            "\t",
            "\r",
            "\n",
            "\u{5c1}",
            "\u{64b}",
            "\u{301}",
            "\u{600}",
            "\u{200d}",
            "\u{200f}",
            "漢",
            "👩",
            "\u{1f1fa}",
            "क",
            "\u{94d}",
            "각",
        ];
        let mut seed = 7_usize;
        for _ in 0..3000 {
            let mut text = String::new();
            for _ in 0..12 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                text.push_str(signs[(seed >> 33) % signs.len()]);
            }
            let expected: Vec<(usize, &str)> = text.grapheme_indices(true).collect();
            assert_eq!(
                unicode_graphemes(&text).collect::<Vec<_>>(),
                expected,
                "{text:?}"
            );
        }
        for ch in ('\0'..='\u{fff}').filter(|&ch| is_letter_cell(ch)) {
            assert_eq!(ch.width(), Some(1), "{ch:?}");
        }
    }

    #[test]
    fn invisible_sign_is_found_in_any_text() {
        for ch in ('\0'..=char::MAX).filter(|&ch| is_invisible(ch)) {
            assert!(has_invisible(&format!("اб漢{ch}")), "{ch:?}");
        }
        assert!(!has_invisible("שלום, مرحبا «漢» é — 👩"));
    }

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
    fn emoji_are_told_from_text_signs() {
        for emoji in [
            "😀",
            "🐸",
            "👍\u{1f3fd}",
            "🇺🇿",
            "❤\u{fe0f}",
            "1\u{fe0f}\u{20e3}",
            "⌚",
            "🧑\u{200d}💻",
        ] {
            assert!(is_emoji(emoji), "{emoji:?}");
        }
        for text in ["", "a", "漢", "é", "→", "❤", "⌚\u{fe0e}", "𠀀", "한"] {
            assert!(!is_emoji(text), "{text:?}");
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

    /// Как ни порезана строка на куски, графемы в ней те же.
    #[test]
    fn graphemes_are_not_split_between_chunks() {
        let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
        let text = format!("ab\tё漢{family}🇺🇿🇷🇺e\u{301}xनमस्ते👍\u{1f3fd}!");
        let all_graphemes: Vec<Grapheme> = graphemes(&text, 0, TAB_WIDTH).collect();
        let char_starts: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();
        for &first in &char_starts {
            for &second in char_starts.iter().filter(|&&second| second >= first) {
                let chunks = [&text[..first], &text[first..second], &text[second..]];
                let pieces: Vec<Cow<str>> = whole_graphemes(chunks.into_iter()).collect();
                assert_eq!(pieces.concat(), text);
                let texts = pieces.iter().flat_map(|piece| piece.graphemes(true));
                assert!(
                    texts.eq(all_graphemes.iter().map(|grapheme| grapheme.text)),
                    "{pieces:?}"
                );
                for grapheme in &all_graphemes {
                    let column_and_cell =
                        column_at_cell(chunks.into_iter(), grapheme.cell, TAB_WIDTH);
                    assert_eq!(
                        column_and_cell,
                        (grapheme.column, grapheme.cell),
                        "{chunks:?}"
                    );
                }
            }
        }
        // Каждый символ - свой кусок.
        let chars = text
            .char_indices()
            .map(|(byte, ch)| &text[byte..byte + ch.len_utf8()]);
        let pieces: Vec<Cow<str>> = whole_graphemes(chars).collect();
        let texts = pieces.iter().flat_map(|piece| piece.graphemes(true));
        assert!(texts.eq(all_graphemes.iter().map(|grapheme| grapheme.text)));
    }

    /// На стыке простых букв куски остаются как были, без копий.
    #[test]
    fn chunks_of_plain_letters_pass_untouched() {
        let chunks = ["let x", " = 1; // раз", "два"];
        let pieces: Vec<Cow<str>> = whole_graphemes(chunks.into_iter()).collect();
        assert_eq!(pieces, chunks);
        assert!(pieces.iter().all(|piece| matches!(piece, Cow::Borrowed(_))));
    }

    #[test]
    fn endless_grapheme_is_not_collected_whole() {
        let marks = "\u{301}".repeat(MAX_JOINED_SIZE);
        let chunks = marks.as_bytes().chunks(1000);
        let pieces = whole_graphemes(chunks.map(|chunk| std::str::from_utf8(chunk).unwrap()));
        let lengths: Vec<usize> = pieces.map(|piece| piece.len()).collect();
        assert_eq!(lengths.iter().sum::<usize>(), marks.len());
        assert!(
            lengths
                .iter()
                .all(|&length| length <= MAX_JOINED_SIZE + 1000),
            "{lengths:?}"
        );
    }

    #[test]
    fn invisible_signs_are_found_outside_of_emoji_and_syllables() {
        let columns = |text: &str| -> Vec<usize> {
            let graphemes: Vec<Grapheme> = graphemes(text, 0, TAB_WIDTH).collect();

            graphemes
                .iter()
                .flat_map(|it| it.invisible_columns().collect::<Vec<_>>())
                .collect()
        };
        assert_eq!(columns("a\u{200b}b"), [1]);
        assert_eq!(columns("a\u{202e}b\u{2069}\u{feff}"), [1, 3, 4]);
        // Соединитель после латинской буквы ничего не соединяет.
        assert_eq!(columns("a\u{200d}b"), [1]);
        assert_eq!(
            columns("👩\u{200d}💻 ❤\u{fe0f} क\u{94d}\u{200d}ष é e\u{301} שלום"),
            []
        );
    }

    #[test]
    fn quick_look_at_a_text_misses_no_sign() {
        for ch in '\0'..=char::MAX {
            let text = format!("a{ch}ж");
            assert_eq!(has_invisible(&text), is_invisible(ch), "{ch:?}");
            assert_eq!(is_simple_script(&text), ch < '\u{580}', "{ch:?}");
        }
        assert!(is_simple_script(""));
        let long = "ж".repeat(BLOCK_SIZE) + "א";
        assert!(!is_simple_script(&long));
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
            let column_and_cell = column_at_cell([text].into_iter(), usize::MAX, TAB_WIDTH);
            assert_eq!(column_and_cell, (last.next(), last.end), "{text:?}");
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
