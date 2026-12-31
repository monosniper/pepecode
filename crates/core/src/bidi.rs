//! Порядок показа строк с письмом справа налево по алгоритму bidi: в каких ячейках стоит каждая
//! графема и где у неё курсор.

mod mirrored_signs;
mod runs;

use std::{
    borrow::Cow,
    ops::Range,
    sync::{Arc, Mutex, PoisonError},
};

use unicode_bidi::{BidiClass, bidi_class};

use crate::cells::{graphemes, is_simple_script, segmented_end, single_letter_size};
use mirrored_signs::MIRRORED;
use runs::{Run, level_runs, put_in_visual_order, row_runs};

/// Направление строки.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    LeftToRight,
    RightToLeft,
}

/// Есть ли в тексте то, что меняет порядок показа: буквы справа налево или знаки, которые его
/// задают. Строку спрашивают на каждый её показ, поэтому сверяются отрезки Unicode, а не таблица, и
/// только там, где такие символы возможны по первому байту.
pub fn has_right_to_left(text: &str) -> bool {
    let is_right_to_left = |ch| {
        matches!(ch,
            '\u{590}'..='\u{8ff}' | '\u{200f}' | '\u{202b}' | '\u{202e}' | '\u{2067}'
            | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefe}' | '\u{10800}'..='\u{10fff}'
            | '\u{1e800}'..='\u{1efff}')
    };

    let is_possible = |byte: u8| matches!(byte, 0xd6..=0xe0 | 0xe2 | 0xef | 0xf0);
    if is_simple_script(text) {
        return false;
    }
    // Символы проверяются от первого возможного байта: он начинает символ.
    let first_byte = text.as_bytes().iter().position(|&byte| is_possible(byte));

    first_byte.is_some_and(|first| text[first..].chars().any(is_right_to_left))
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

const PARAGRAPH_BREAKS: [char; 7] = ['\n', '\r', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2029}'];

/// Строка без разделителей абзацев: показывается она одним абзацем, а шейпинг на нескольких разного
/// направления паникует. Разделитель заменяется пробелом той же длины в байтах, чтобы байты глифов
/// оставались байтами исходной строки: по ним ищутся участки цвета.
pub fn without_paragraph_breaks(text: &str) -> Cow<'_, str> {
    // Разделители начинаются с управляющих байтов и с байтов U+0085 и U+2029. Блок проверяется без
    // ветвлений: строка бывает длинной.
    let may_contain = text.as_bytes().chunks(128).any(|block| {
        (block.iter()).fold(false, |has_candidate, &byte| {
            has_candidate | (byte < b' ') | (byte == 0xc2) | (byte == 0xe2)
        })
    });
    if !may_contain || !text.contains(PARAGRAPH_BREAKS) {
        return text.into();
    }

    (text.chars())
        .map(|ch| match ch {
            '\u{85}' => '\u{a0}',
            '\u{2029}' => '\u{2007}',
            ch if PARAGRAPH_BREAKS.contains(&ch) => ' ',
            ch => ch,
        })
        .collect::<String>()
        .into()
}

/// Направление строки с текстом `text`, если в ней есть письмо справа налево и её порядок показа
/// отличается от порядка символов.
pub fn line_direction(text: &str) -> Option<Direction> {
    has_right_to_left(text).then(|| direction(text.chars()))
}

/// Место графемы на экране. Числа - `u32`: их по шесть на каждый знак строки любой длины.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedGrapheme {
    /// Номер первого символа и символа за графемой.
    pub column: u32,
    pub next: u32,
    /// Номер первого байта.
    pub byte: u32,
    /// Ячейка, с которой графема начиналась бы, если бы знаки шли в порядке символов.
    pub cell: u32,
    /// Ячейка левого края на экране и ширина.
    pub left: u32,
    pub width: u32,
    pub is_right_to_left: bool,
}

impl PlacedGrapheme {
    /// Ячейка курсора, который стоит перед графемой: он у того её края, с которого её читают.
    pub fn caret(&self) -> u32 {
        match self.is_right_to_left {
            true => self.left + self.width,
            false => self.left,
        }
    }
}

/// Графемы текста `text`, которые стоят слева направо в порядке символов. Длинная строка
/// раскладывается на каждую букву, поэтому буквы проходятся без разбора на графемы.
fn logical_places(text: &str, tab_width: usize) -> Vec<PlacedGrapheme> {
    let mut placed_graphemes: Vec<PlacedGrapheme> = Vec::with_capacity(text.chars().count());
    let bytes = text.as_bytes();
    let (mut byte, mut column, mut cell) = (0, 0, 0);
    let mut push = |byte: usize, count: u32, width: u32| {
        placed_graphemes.push(PlacedGrapheme {
            column,
            next: column + count,
            byte: byte as u32,
            cell,
            left: cell,
            width,
            is_right_to_left: false,
        });
        column += count;
        cell += width;
    };
    let mut segmented_cell = 0;
    while byte < bytes.len() {
        while let Some(size) = single_letter_size(&bytes[byte..]) {
            push(byte, 1, 1);
            segmented_cell += 1;
            byte += size;
        }
        let end = segmented_end(text, byte);
        for grapheme in graphemes(&text[byte..end], segmented_cell, tab_width) {
            let width = grapheme.end - grapheme.cell;
            let count = grapheme.next() - grapheme.column;
            push(byte + grapheme.byte, count as u32, width as u32);
            segmented_cell = grapheme.end;
        }
        byte = end;
    }

    placed_graphemes
}

/// Участок, который читают в одну сторону: номера графем и ячейки на экране.
type PlacedRun = (Range<usize>, Range<u32>);

/// Места графем текста `text` в порядке символов, если его направление - `direction`.
pub fn place(text: &str, tab_width: usize, direction: Direction) -> Vec<PlacedGrapheme> {
    place_runs(text, tab_width, level_runs(text, direction)).0
}

/// Места графем и участки `runs`, то и другое - в порядке символов.
fn place_runs(
    text: &str,
    tab_width: usize,
    mut runs: Vec<Run>,
) -> (Vec<PlacedGrapheme>, Vec<PlacedRun>) {
    let mut placed_graphemes = logical_places(text, tab_width);
    put_in_visual_order(&mut runs);
    let mut in_text: Vec<usize> = (0..runs.len()).collect();
    in_text.sort_unstable_by_key(|&index| runs[index].0.start);
    // Участок идёт до начала следующего. Сначала известна только его ширина.
    let mut places = vec![(0..0, 0..0); runs.len()];
    let mut start = 0;
    for &index in &in_text {
        let end_column = runs[index].0.end as u32;
        let count = placed_graphemes[start..]
            .iter()
            .take_while(|it| it.column < end_column);
        let graphemes = start..start + count.count();
        start = graphemes.end;
        let cells = match &placed_graphemes[graphemes.clone()] {
            [first, .., last] => first.cell..last.cell + last.width,
            [only] => only.cell..only.cell + only.width,
            [] => 0..0,
        };
        places[index] = (graphemes, cells);
    }
    let mut run_left = 0;
    for ((_, level), (graphemes, cells)) in runs.iter().zip(&mut places) {
        let is_right_to_left = level % 2 == 1;
        for grapheme in &mut placed_graphemes[graphemes.clone()] {
            grapheme.is_right_to_left = is_right_to_left;
            grapheme.left = run_left
                + match is_right_to_left {
                    true => cells.end - (grapheme.cell + grapheme.width),
                    false => grapheme.cell - cells.start,
                };
        }
        *cells = run_left..run_left + (cells.end - cells.start);
        run_left = cells.end;
    }
    let places = in_text.iter().map(|&index| places[index].clone());

    (placed_graphemes, places.collect())
}

/// Строка, в которой есть письмо справа налево, и места её графем на экране.
#[derive(Debug)]
pub struct LineOrder {
    pub text: Arc<str>,
    pub tab_width: usize,
    pub direction: Direction,
    /// Места графем в порядке символов.
    pub placed_graphemes: Vec<PlacedGrapheme>,
    /// Участки в порядке символов.
    runs: Vec<PlacedRun>,
    /// Уровни участков строки.
    levels: Vec<Run>,
    /// Ряды перенесённой строки, которые спрашивали: символы строки и их места в ряду.
    rows: Mutex<Vec<(Range<usize>, Arc<LineOrder>)>>,
}

impl LineOrder {
    pub fn new(text: Arc<str>, tab_width: usize, direction: Direction) -> Self {
        let levels = level_runs(&without_paragraph_breaks(&text), direction);

        Self::with_levels(text, tab_width, direction, levels)
    }

    fn with_levels(
        text: Arc<str>,
        tab_width: usize,
        direction: Direction,
        levels: Vec<Run>,
    ) -> Self {
        let shown_text = without_paragraph_breaks(&text);
        let (placed_graphemes, runs) = place_runs(&shown_text, tab_width, levels.clone());

        LineOrder {
            placed_graphemes,
            runs,
            levels,
            rows: Mutex::default(),
            text,
            tab_width,
            direction,
        }
    }

    /// Порядок ряда, в котором от перенесённой строки стоят символы `columns`. Направление букв и
    /// чисел в нём - то же, что во всей строке, а переставляются они в пределах ряда. Посчитанное
    /// помнится, пока ряды не разделили иначе.
    pub fn row(&self, columns: Range<usize>) -> Arc<LineOrder> {
        let mut rows = self.rows.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, row)) = rows.iter().find(|(it, _)| *it == columns) {
            return Arc::clone(row);
        }
        let byte_of = |column: usize| {
            let index = (self.placed_graphemes).partition_point(|it| (it.column as usize) < column);
            let grapheme = self.placed_graphemes.get(index);

            grapheme.map_or(self.text.len(), |it| it.byte as usize)
        };
        let text = &self.text[byte_of(columns.start)..byte_of(columns.end)];
        let levels = row_runs(&self.levels, columns.clone(), text, self.direction);
        let row = Self::with_levels(text.into(), self.tab_width, self.direction, levels);
        let row = Arc::new(row);
        rows.retain(|(it, _)| it.end <= columns.start || columns.end <= it.start);
        rows.push((columns, Arc::clone(&row)));

        row
    }

    /// Ячейка курсора перед символом `column`; за концом текста - у края, где строка кончается.
    pub fn caret_cell(&self, column: usize) -> usize {
        let index = self
            .placed_graphemes
            .partition_point(|grapheme| grapheme.next as usize <= column);

        match self.placed_graphemes.get(index) {
            Some(grapheme) => grapheme.caret() as usize,
            None => end_cell(&self.placed_graphemes, self.direction),
        }
    }

    /// На сколько ячеек сдвинут курсор перед символом `column`, когда в строке раздвинуты места
    /// `gaps`: перед каким символом и сколько ячеек. Сдвигается то, что стоит на экране правее.
    pub fn caret_shift(
        &self,
        column: usize,
        gaps: impl IntoIterator<Item = (usize, usize)>,
    ) -> usize {
        let index = self
            .placed_graphemes
            .partition_point(|grapheme| grapheme.next as usize <= column);
        let grapheme = self.placed_graphemes.get(index);
        let is_shifted = |gap: usize| match grapheme {
            Some(grapheme) => self.caret_cell(gap) <= grapheme.left as usize,
            // Конец строки справа налево - у левого края, и сдвигать его нечему.
            None => self.direction == Direction::LeftToRight,
        };
        let shifts = gaps.into_iter().filter(|&(gap, _)| is_shifted(gap));

        shifts.map(|(_, width)| width).sum()
    }

    /// Графемы, которые видны в ячейках `cells`, отрезками подряд идущих.
    pub fn visible_parts(&self, cells: &Range<usize>) -> Vec<Range<usize>> {
        let mut parts: Vec<Range<usize>> = Vec::new();
        let cells = cells.start as u32..cells.end as u32;
        let is_seen = |left: u32, right: u32| left < cells.end && right >= cells.start;
        let seen_runs = (self.runs.iter()).filter(|(_, run)| is_seen(run.start, run.end));
        for index in seen_runs.flat_map(|(graphemes, _)| graphemes.clone()) {
            let grapheme = &self.placed_graphemes[index];
            if !is_seen(grapheme.left, grapheme.left + grapheme.width) {
                continue;
            }
            match parts.last_mut() {
                Some(part) if part.end == index => part.end += 1,
                _ => parts.push(index..index + 1),
            }
        }

        parts
    }
}

/// Знак, рисунком которого показан `ch` в тексте справа налево; байтов в нём столько же.
pub fn mirrored(ch: char) -> char {
    let found = MIRRORED.binary_search_by_key(&ch, |&(sign, _)| sign);

    found.map_or(ch, |index| MIRRORED[index].1)
}

/// Ячейка конца строки: правый край, а у строки справа налево - левый.
pub fn end_cell(placed_graphemes: &[PlacedGrapheme], direction: Direction) -> usize {
    match direction {
        Direction::LeftToRight => placed_graphemes
            .last()
            .map_or(0, |last| (last.cell + last.width) as usize),
        Direction::RightToLeft => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_direction_is_known_only_for_right_to_left_text() {
        assert_eq!(line_direction("שלום"), Some(Direction::RightToLeft));
        assert_eq!(line_direction("a שלום"), Some(Direction::LeftToRight));
        assert_eq!(line_direction("abc"), None);
        let text = "ש".repeat(100_000);
        assert_eq!(line_direction(&text), Some(Direction::RightToLeft));
    }
    use crate::TAB_WIDTH;

    /// Текст в том порядке, в каком он виден слева направо.
    fn visual_text(text: &str, direction: Direction) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut placed_graphemes = place(text, TAB_WIDTH, direction);
        placed_graphemes.sort_by_key(|grapheme| grapheme.left);

        (placed_graphemes.iter())
            .flat_map(|it| chars[it.column as usize..it.next as usize].iter())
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
        assert_eq!(visual_text("ab אבג cd", left), "ab גבא cd");
        assert_eq!(visual_text("ab אבג cd", right), "cd גבא ab");
        // Число внутри текста справа налево читается слева направо, а скобки остаются парными.
        assert_eq!(visual_text("אב 12 ג", right), "ג 12 בא");
        assert_eq!(visual_text("x(אב)", left), "x(בא)");
        assert_eq!(visual_text("ab", left), "ab");
    }

    #[test]
    fn mirrored_signs_swap_and_keep_their_size() {
        assert!(MIRRORED.is_sorted(), "по таблице ищут делением пополам");
        for (sign, other) in MIRRORED {
            assert_eq!((mirrored(sign), mirrored(other)), (other, sign));
            assert_eq!(sign.len_utf8(), other.len_utf8());
        }
        for pair in ["()", "<>", "«»", "≤≥", "∈∋", "⟨⟩", "「」", "（）"] {
            let signs: Vec<char> = pair.chars().collect();
            assert_eq!(mirrored(signs[0]), signs[1], "{pair}");
        }
        for sign in ['א', 'a', '"', '→'] {
            assert_eq!(mirrored(sign), sign);
        }
    }

    #[test]
    fn caret_stands_at_the_reading_edge_of_its_letter() {
        let caret = |text: &str, column, direction| {
            LineOrder::new(text.into(), TAB_WIDTH, direction).caret_cell(column)
        };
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

    /// Число после арабской буквы читается по ней, даже если буква осталась в прошлом ряду.
    #[test]
    fn row_of_a_wrapped_line_remembers_the_letters_before_it() {
        for text in ["مرحبا 123-456", "abc مرحبا 123-456", "مرحبا\t123-456"] {
            let line = LineOrder::new(text.into(), TAB_WIDTH, direction(text.chars()));
            let length = text.chars().count();
            let row = line.row(length - 7..length);
            let shown = |order: &LineOrder, columns: Range<usize>| -> String {
                let chars: Vec<char> = order.text.chars().collect();
                let mut graphemes = order.placed_graphemes[columns].to_vec();
                graphemes.sort_by_key(|grapheme| grapheme.left);

                graphemes
                    .iter()
                    .map(|it| chars[it.column as usize])
                    .collect()
            };
            assert_eq!(&*row.text, "123-456");
            assert_eq!(shown(&row, 0..7), "456-123", "{text}");
            assert_eq!(shown(&row, 0..7), shown(&line, length - 7..length));
            assert!(Arc::ptr_eq(&row, &line.row(length - 7..length)));
        }
    }

    #[test]
    fn wide_signs_and_tabs_keep_their_width() {
        let placed_graphemes = place("א漢\tב", TAB_WIDTH, Direction::RightToLeft);
        let places: Vec<(u32, u32)> = placed_graphemes
            .iter()
            .map(|it| (it.left, it.width))
            .collect();
        assert_eq!(places, [(4, 1), (2, 2), (1, 1), (0, 1)]);
    }

    #[test]
    fn separators_inside_a_line_do_not_lose_its_text() {
        let text = "אב\u{2029}גד\u{85}x";
        let placed_graphemes = place(text, TAB_WIDTH, Direction::LeftToRight);
        assert_eq!(placed_graphemes.len(), 7);
        let mut left_cells: Vec<u32> = (placed_graphemes.iter().filter(|it| it.width > 0))
            .map(|it| it.left)
            .collect();
        left_cells.sort_unstable();
        left_cells.dedup();
        assert_eq!(
            left_cells.len(),
            placed_graphemes.iter().filter(|it| it.width > 0).count()
        );
        assert_eq!(place("", TAB_WIDTH, Direction::RightToLeft), []);
    }

    #[test]
    fn paragraph_breaks_become_spaces_of_the_same_byte_length() {
        let text = "a\u{85}b\u{2029}c\rd";
        let cleaned_text = without_paragraph_breaks(text);
        assert_eq!(cleaned_text.len(), text.len());
        assert!(!cleaned_text.contains(PARAGRAPH_BREAKS));
        assert_eq!(cleaned_text.find('c'), text.find('c'));
        assert!(matches!(without_paragraph_breaks("abc"), Cow::Borrowed(_)));
    }
}
