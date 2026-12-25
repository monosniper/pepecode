//! Порядок показа строк с письмом справа налево по алгоритму bidi: в каких ячейках стоит каждая
//! графема и где у неё курсор.

use std::ops::Range;

use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};

use crate::cells::{graphemes, is_simple_script};

/// Строка длиннее стольких символов показывается в порядке символов: порядок показа зависит от всей
/// строки, а раскладывать её целиком на каждый кадр долго.
pub const MAX_LEN: usize = 4096;

/// Направление строки.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    LeftToRight,
    RightToLeft,
}

/// Есть ли в тексте то, что меняет порядок показа: буквы справа налево или знаки, которые его
/// задают. Строку спрашивают на каждый её показ, поэтому сверяются отрезки Unicode, а не таблица.
pub fn has_right_to_left(text: &str) -> bool {
    let is_right_to_left = |ch| {
        matches!(ch,
            '\u{590}'..='\u{8ff}' | '\u{200f}' | '\u{202b}' | '\u{202e}' | '\u{2067}'
            | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefe}' | '\u{10800}'..='\u{10fff}'
            | '\u{1e800}'..='\u{1efff}')
    };

    !is_simple_script(text) && text.chars().any(is_right_to_left)
}

/// Направление строки с текстом `text` - по первой сильной букве. То, что стоит внутри изоляции
/// (U+2066-U+2069), не считается.
pub fn direction(text: impl Iterator<Item = char>) -> Direction {
    let mut isolate_depth = 0_usize;
    for ch in text {
        match bidi_class(ch) {
            BidiClass::LRI | BidiClass::RLI | BidiClass::FSI => isolate_depth += 1,
            BidiClass::PDI => isolate_depth = isolate_depth.saturating_sub(1),
            BidiClass::L if isolate_depth == 0 => return Direction::LeftToRight,
            BidiClass::R | BidiClass::AL if isolate_depth == 0 => return Direction::RightToLeft,
            _ => {}
        }
    }

    Direction::LeftToRight
}

/// Направление строки с текстом `text`, если её порядок показа отличается от порядка символов.
pub fn line_direction(text: &str) -> Option<Direction> {
    if !has_right_to_left(text) || text.chars().nth(MAX_LEN).is_some() {
        return None;
    }

    Some(direction(text.chars()))
}

/// Место графемы на экране.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedGrapheme {
    /// Номер первого символа и символа за графемой.
    pub column: usize,
    pub next: usize,
    /// Ячейка, с которой графема начиналась бы, если бы знаки шли в порядке символов.
    pub cell: usize,
    /// Ячейка левого края на экране и ширина.
    pub left: usize,
    pub width: usize,
    pub is_right_to_left: bool,
}

impl PlacedGrapheme {
    /// Ячейка курсора, который стоит перед графемой: он у того её края, с которого её читают.
    pub fn caret(&self) -> usize {
        match self.is_right_to_left {
            true => self.left + self.width,
            false => self.left,
        }
    }
}

/// Места графем текста `text` в порядке символов, если его направление - `direction`.
pub fn place(text: &str, tab_width: usize, direction: Direction) -> Vec<PlacedGrapheme> {
    let level = match direction {
        Direction::LeftToRight => Level::ltr(),
        Direction::RightToLeft => Level::rtl(),
    };
    let logical: Vec<_> = graphemes(text, 0, tab_width).collect();
    let mut placed: Vec<PlacedGrapheme> = (logical.iter())
        .map(|grapheme| PlacedGrapheme {
            column: grapheme.column,
            next: grapheme.next(),
            cell: grapheme.cell,
            left: grapheme.cell,
            width: grapheme.end - grapheme.cell,
            is_right_to_left: false,
        })
        .collect();
    let info = BidiInfo::new(text, Some(level));
    // Графемы по байтам участка.
    let in_bytes = |bytes: &Range<usize>| -> Range<usize> {
        let index = |byte| logical.partition_point(|grapheme| grapheme.byte < byte);

        index(bytes.start)..index(bytes.end)
    };
    let mut left = 0;
    // Внутри строки бывают разделители абзацев, кроме перевода строки: участки идут друг за другом.
    for paragraph in &info.paragraphs {
        let (levels, runs) = info.visual_runs(paragraph, paragraph.range.clone());
        for run in runs {
            let is_right_to_left = levels[run.start].is_rtl();
            let mut place = |grapheme: &mut PlacedGrapheme| {
                (grapheme.left, grapheme.is_right_to_left) = (left, is_right_to_left);
                left += grapheme.width;
            };
            let run_graphemes = placed[in_bytes(&run)].iter_mut();
            match is_right_to_left {
                true => run_graphemes.rev().for_each(&mut place),
                false => run_graphemes.for_each(&mut place),
            }
        }
    }

    placed
}

/// Парные знаки, у которых справа налево другой рисунок: открывающий и закрывающий меняются местами.
const MIRRORED: [(char, char); 7] = [
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('<', '>'),
    ('«', '»'),
    ('‹', '›'),
    ('≤', '≥'),
];

/// Знак, рисунком которого показан `ch` в тексте справа налево; байтов в нём столько же.
pub fn mirrored(ch: char) -> char {
    let pair = MIRRORED
        .iter()
        .find(|&&(open, close)| ch == open || ch == close);

    pair.map_or(ch, |&(open, close)| if ch == open { close } else { open })
}

/// Ячейка курсора перед символом `column` текста `text`; за концом текста - у края, где строка
/// кончается.
pub fn caret_cell(text: &str, column: usize, tab_width: usize, direction: Direction) -> usize {
    let placed = place(text, tab_width, direction);
    match placed.iter().find(|grapheme| column < grapheme.next) {
        Some(grapheme) => grapheme.caret(),
        None => end_cell(&placed, direction),
    }
}

/// Ячейка конца строки: правый край, а у строки справа налево - левый.
pub fn end_cell(placed: &[PlacedGrapheme], direction: Direction) -> usize {
    match direction {
        Direction::LeftToRight => placed.iter().map(|grapheme| grapheme.width).sum(),
        Direction::RightToLeft => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_line_is_shown_in_the_order_of_its_letters() {
        assert_eq!(line_direction("שלום"), Some(Direction::RightToLeft));
        assert_eq!(line_direction("a שלום"), Some(Direction::LeftToRight));
        assert_eq!(line_direction("abc"), None);
        let text = "ש".repeat(MAX_LEN);
        assert_eq!(line_direction(&text), Some(Direction::RightToLeft));
        assert_eq!(line_direction(&(text + "ש")), None);
    }
    use crate::TAB_WIDTH;

    /// Текст в том порядке, в каком он виден слева направо.
    fn shown(text: &str, direction: Direction) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut placed = place(text, TAB_WIDTH, direction);
        placed.sort_by_key(|grapheme| grapheme.left);

        (placed.iter())
            .flat_map(|grapheme| chars[grapheme.column..grapheme.next].iter())
            .collect()
    }

    #[test]
    fn first_strong_letter_sets_the_direction() {
        let of = |text: &str| direction(text.chars());
        assert_eq!(of("  1. abc שלום"), Direction::LeftToRight);
        assert_eq!(of("  1. שלום abc"), Direction::RightToLeft);
        assert_eq!(of("(مرحبا) abc"), Direction::RightToLeft);
        assert_eq!(of("123 !"), Direction::LeftToRight);
        // Изолированный кусок направления строки не меняет, а буква за ним - задаёт.
        assert_eq!(of("\u{2067}שלום\u{2069} abc"), Direction::LeftToRight);
        assert_eq!(of("\u{2066}abc\u{2069} שלום"), Direction::RightToLeft);
        assert_eq!(
            of("\u{2067}\u{2066}a\u{2069}ש\u{2069} שלום"),
            Direction::RightToLeft
        );
    }

    #[test]
    fn letters_right_to_left_are_told_from_the_rest() {
        for text in [
            "שלום",
            "x مرحبا",
            "a\u{202e}b",
            "a\u{200f}",
            "a\u{2067}b",
            "\u{fb1d}",
            "\u{1e900}",
        ] {
            assert!(has_right_to_left(text), "{text:?}");
        }
        for text in [
            "",
            "abc",
            "привет",
            "你好世界",
            "👩\u{200d}💻",
            "नमस्ते",
            "สวัสดี",
            "\u{feff}a\u{200b}",
        ] {
            assert!(!has_right_to_left(text), "{text:?}");
        }
    }

    #[test]
    fn mixed_line_is_shown_in_the_order_of_reading() {
        let (left, right) = (Direction::LeftToRight, Direction::RightToLeft);
        assert_eq!(shown("ab אבג cd", left), "ab גבא cd");
        assert_eq!(shown("ab אבג cd", right), "cd גבא ab");
        // Число внутри текста справа налево читается слева направо, а скобки остаются парными.
        assert_eq!(shown("אב 12 ג", right), "ג 12 בא");
        assert_eq!(shown("x(אב)", left), "x(בא)");
        assert_eq!(shown("ab", left), "ab");
    }

    #[test]
    fn mirrored_signs_swap_and_keep_their_size() {
        for (open, close) in MIRRORED {
            assert_eq!((mirrored(open), mirrored(close)), (close, open));
            assert_eq!(open.len_utf8(), close.len_utf8());
        }
        assert_eq!(mirrored('א'), 'א');
    }

    #[test]
    fn caret_stands_at_the_reading_edge_of_its_letter() {
        let caret = |text, column, direction| caret_cell(text, column, TAB_WIDTH, direction);
        let left = Direction::LeftToRight;
        // "ab" в ячейках 0-1, буквы справа налево - в 4, 3, 2.
        let cells: Vec<usize> = (0..=5).map(|column| caret("abאבג", column, left)).collect();
        assert_eq!(cells, [0, 1, 5, 4, 3, 5]);
        let right = Direction::RightToLeft;
        let cells: Vec<usize> = (0..=3).map(|column| caret("אבג", column, right)).collect();
        assert_eq!(cells, [3, 2, 1, 0]);
        // Буква с огласовкой - одно место.
        assert_eq!(caret("שׁל", 1, right), 2);
        assert_eq!(caret("שׁל", 2, right), 1);
    }

    #[test]
    fn wide_signs_and_tabs_keep_their_width() {
        let placed = place("א漢\tב", TAB_WIDTH, Direction::RightToLeft);
        let places: Vec<(usize, usize)> = placed.iter().map(|it| (it.left, it.width)).collect();
        assert_eq!(places, [(4, 1), (2, 2), (1, 1), (0, 1)]);
    }

    #[test]
    fn separators_inside_a_line_do_not_lose_its_text() {
        let text = "אב\u{2029}גד\u{85}x";
        let placed = place(text, TAB_WIDTH, Direction::LeftToRight);
        assert_eq!(placed.len(), 7);
        let mut lefts: Vec<usize> = (placed.iter().filter(|it| it.width > 0))
            .map(|it| it.left)
            .collect();
        lefts.sort_unstable();
        lefts.dedup();
        assert_eq!(lefts.len(), placed.iter().filter(|it| it.width > 0).count());
        assert_eq!(place("", TAB_WIDTH, Direction::RightToLeft), []);
    }
}
