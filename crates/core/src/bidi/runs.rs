//! Участки строки, которые читают в одну сторону, и их порядок на экране (UAX #9). Строку без знаков,
//! которые сами задают направление, проходит `simple_runs`: длинная строка считается заново на
//! каждую букву, и общий алгоритм в кадр не помещается. Остальные считает `unicode-bidi`.

use std::{ops::Range, sync::LazyLock};

use unicode_bidi::{
    BidiClass, BidiDataSource, BidiInfo, Level, bidi_class, data_source::BidiMatchedOpeningBracket,
};

use super::Direction;

/// Участок одного уровня: символы текста и сам уровень, нечётный - справа налево.
pub(super) type Run = (Range<usize>, u8);

/// Участки текста `text`, направление которого - `direction`, в порядке символов.
pub(super) fn level_runs(text: &str, direction: Direction) -> Vec<Run> {
    simple_runs(text, direction).unwrap_or_else(|| all_runs(text, direction))
}

fn all_runs(text: &str, direction: Direction) -> Vec<Run> {
    let level = match direction {
        Direction::LeftToRight => Level::ltr(),
        Direction::RightToLeft => Level::rtl(),
    };
    let info = BidiInfo::new_with_data_source(&BidiClasses, text, Some(level));
    let mut runs: Vec<Run> = Vec::new();
    let mut column = 0;
    for paragraph in &info.paragraphs {
        let levels = info.reordered_levels(paragraph, paragraph.range.clone());
        // Уровни названы по байтам.
        for (byte, _) in text[paragraph.range.clone()].char_indices() {
            let level = levels[paragraph.range.start + byte].number();
            match runs.last_mut() {
                Some((columns, last_level)) if *last_level == level => columns.end += 1,
                _ => runs.push((column..column + 1, level)),
            }
            column += 1;
        }
    }

    runs
}

/// Участки `runs` ряда экрана, в котором от строки стоят только символы `columns`: их `text`, а
/// направление строки - `direction`. Уровни считаются по всей строке, а порядок и пробелы на конце -
/// по ряду.
pub(super) fn row_runs(
    runs: &[Run],
    columns: Range<usize>,
    text: &str,
    direction: Direction,
) -> Vec<Run> {
    let is_space = |ch: &char| {
        use BidiClass::{BN, FSI, LRE, LRI, LRO, PDF, PDI, RLE, RLI, RLO, WS};

        matches!(
            bidi_class(*ch),
            WS | BN | FSI | LRI | PDI | RLI | LRE | LRO | RLE | RLO | PDF
        )
    };
    let text_end = columns.end - text.chars().rev().take_while(is_space).count();
    let first = runs.partition_point(|(run, _)| run.end <= columns.start);
    let mut row_runs: Vec<Run> = (runs[first..].iter())
        .map(|(run, level)| (run.start.max(columns.start)..run.end.min(text_end), *level))
        .take_while(|(run, _)| run.start < run.end)
        .collect();
    if text_end < columns.end {
        // Пробелы на конце ряда идут в направлении строки (L1).
        row_runs.push((text_end..columns.end, base_level(direction)));
    }
    for (run, _) in &mut row_runs {
        *run = run.start - columns.start..run.end - columns.start;
    }

    row_runs
}

fn base_level(direction: Direction) -> u8 {
    match direction {
        Direction::LeftToRight => 0,
        Direction::RightToLeft => 1,
    }
}

/// Ставит участки, которые идут в порядке символов, в тот порядок, в каком они стоят на экране (L2).
pub(super) fn put_in_visual_order(runs: &mut [Run]) {
    let highest = runs.iter().map(|(_, level)| *level).max().unwrap_or(0);
    for lowest in (1..=highest).rev() {
        for run_group in runs.chunk_by_mut(|one, next| (one.1 >= lowest) == (next.1 >= lowest)) {
            if run_group[0].1 >= lowest {
                run_group.reverse();
            }
        }
    }
}

/// Классы bidi: у символов из двух байт UTF-8 - из таблицы по номеру, а не поиском.
struct BidiClasses;

const TABLE_SIZE: usize = 0x800;

static CLASS_TABLE: LazyLock<[BidiClass; TABLE_SIZE]> = LazyLock::new(|| {
    std::array::from_fn(|code| char::from_u32(code as u32).map_or(BidiClass::L, bidi_class))
});

impl BidiDataSource for BidiClasses {
    fn bidi_class(&self, ch: char) -> BidiClass {
        match CLASS_TABLE.get(ch as usize) {
            Some(class) => *class,
            None => bidi_class(ch),
        }
    }
}

/// Сколько открытых скобок самое большее ждут пары (BD16).
const MAX_OPEN_BRACKETS: usize = 63;

/// Участки текста, в котором нет знаков, задающих направление; `None` - такие знаки есть. Названия
/// в скобках - правила UAX #9; `classes` - классы кусков (`Pieces`).
fn simple_runs(text: &str, direction: Direction) -> Option<Vec<Run>> {
    let base = match direction {
        Direction::LeftToRight => BidiClass::L,
        Direction::RightToLeft => BidiClass::R,
    };
    let pieces = pieces(text)?;
    let original = &pieces.classes;
    let mut classes = match original.contains(&BidiClass::BN) {
        true => {
            let mut kept_classes = resolved_classes(&pieces.without_invisible(), base).into_iter();
            let mut previous = base;
            // Невидимый знак идёт с тем, что перед ним, а таб - всегда в направлении строки.
            let with_invisible = original.iter().map(|&class| {
                if class != BidiClass::BN {
                    let kept_class = kept_classes.next().unwrap_or(base);
                    previous = match class {
                        BidiClass::S => base,
                        _ => kept_class,
                    };
                }

                previous
            });

            with_invisible.collect()
        }
        false => resolved_classes(&pieces, base),
    };
    // Пробелы перед табом и в конце строки идут в её направлении (L1).
    let tabs = (0..original.len()).filter(|&index| original[index] == BidiClass::S);
    for end in tabs.chain([original.len()]) {
        let spaces = (original[..end].iter().rev())
            .take_while(|&&class| matches!(class, BidiClass::WS | BidiClass::BN));
        let start = end - spaces.count();
        classes[start..(end + 1).min(original.len())].fill(base);
    }

    Some(runs_of(&pieces.ends, &classes, direction))
}

/// Классы кусков `pieces` без невидимых знаков после правил W, N0-N2: остаются буквы и числа.
fn resolved_classes(pieces: &Pieces, base: BidiClass) -> Vec<BidiClass> {
    use BidiClass::{AL, AN, EN, L, NSM, R};

    let mut classes = pieces.classes.clone();
    let (mut previous, mut strong) = (base, base);
    for class in &mut classes {
        // Знак над буквой ведёт себя, как она (W1).
        if *class == NSM {
            *class = previous;
        }
        previous = *class;
        match *class {
            L | R | AL => strong = *class,
            // Цифры после арабской буквы (W2).
            EN if strong == AL => *class = AN,
            _ => {}
        }
        // W3.
        if *class == AL {
            *class = R;
        }
    }
    resolve_numbers(&pieces.ends, &mut classes, base);
    resolve_brackets(&pieces.brackets, &pieces.classes, &mut classes, base);
    resolve_neutrals(&mut classes, base);

    classes
}

/// Текст, поделённый на куски из символов одного класса. Скобка - всегда отдельный кусок. Правила
/// проходят по кускам: их в несколько раз меньше, чем символов.
struct Pieces {
    /// Номер символа за каждым куском.
    ends: Vec<usize>,
    classes: Vec<BidiClass>,
    /// Скобки и номера их кусков.
    brackets: Vec<(usize, BidiMatchedOpeningBracket)>,
}

impl Pieces {
    /// Куски без невидимых знаков (BN): для правил их в тексте нет (X9). Номера символов - в тексте,
    /// который остаётся.
    fn without_invisible(&self) -> Pieces {
        let mut kept = Pieces {
            ends: Vec::with_capacity(self.ends.len()),
            classes: Vec::with_capacity(self.classes.len()),
            brackets: Vec::with_capacity(self.brackets.len()),
        };
        let mut brackets = self.brackets.iter().peekable();
        let (mut start, mut count) = (0, 0);
        for (index, (&end, &class)) in self.ends.iter().zip(&self.classes).enumerate() {
            if class != BidiClass::BN {
                if let Some((_, bracket)) = brackets.next_if(|(piece, _)| *piece == index) {
                    kept.brackets.push((kept.classes.len(), *bracket));
                }
                count += end - start;
                kept.ends.push(count);
                kept.classes.push(class);
            }
            start = end;
        }

        kept
    }
}

/// Куски текста; `None` - в нём есть знаки, задающие направление.
fn pieces(text: &str) -> Option<Pieces> {
    let mut pieces = Pieces {
        ends: Vec::new(),
        classes: Vec::new(),
        brackets: Vec::new(),
    };
    let table = &*CLASS_TABLE;
    let (mut last_class, mut count) = (None, 0);
    for ch in text.chars() {
        let class = (table.get(ch as usize).copied()).unwrap_or_else(|| bidi_class(ch));
        if last_class != Some(class) || class == BidiClass::ON {
            if !is_simple(class) {
                return None;
            }
            if count > 0 {
                pieces.ends.push(count);
            }
            if class == BidiClass::ON
                && let Some(bracket) = BidiClasses.bidi_matched_opening_bracket(ch)
            {
                pieces.brackets.push((pieces.classes.len(), bracket));
            }
            pieces.classes.push(class);
            last_class = Some(class);
        }
        count += 1;
    }
    if count > 0 {
        pieces.ends.push(count);
    }

    Some(pieces)
}

/// Годится ли класс символа для `simple_runs`.
fn is_simple(class: BidiClass) -> bool {
    use BidiClass::{AL, AN, BN, CS, EN, ES, ET, L, NSM, ON, R, S, WS};

    matches!(
        class,
        L | R | AL | EN | AN | ES | ET | CS | NSM | ON | S | WS | BN
    )
}

/// Разделители и знаки при числах (W4-W7). От знаков при числах остаются `EN`, `AN` и нейтральные.
fn resolve_numbers(ends: &[usize], classes: &mut [BidiClass], base: BidiClass) {
    use BidiClass::{AN, CS, EN, ES, ET, L, ON, R};

    for index in 0..classes.len() {
        if !matches!(classes[index], ES | CS) {
            continue;
        }
        let previous_index = index.checked_sub(1);
        let is_single = ends[index] - previous_index.map_or(0, |previous| ends[previous]) == 1;
        let previous_class = previous_index.map(|previous| classes[previous]);
        let next_class = classes.get(index + 1).copied().filter(|_| is_single);
        classes[index] = match (previous_class, classes[index], next_class) {
            (Some(EN), _, Some(EN)) => EN,
            (Some(AN), CS, Some(AN)) => AN,
            _ => ON,
        };
    }
    let (mut previous, mut index) = (base, 0);
    while index < classes.len() {
        if classes[index] == ET {
            let count = (classes[index..].iter().take_while(|&&class| class == ET)).count();
            let is_near_number = previous == EN || classes.get(index + count) == Some(&EN);
            classes[index..index + count].fill(if is_near_number { EN } else { ON });
            index += count - 1;
        }
        previous = classes[index];
        index += 1;
    }
    let mut strong = base;
    for class in classes {
        match *class {
            L | R => strong = *class,
            EN if strong == L => *class = L,
            _ => {}
        }
    }
}

/// Парные скобки получают направление текста внутри них или перед ними (N0). `brackets` - скобки
/// и номера их кусков.
fn resolve_brackets(
    brackets: &[(usize, BidiMatchedOpeningBracket)],
    original: &[BidiClass],
    classes: &mut [BidiClass],
    base: BidiClass,
) {
    use BidiClass::{AN, EN, L, NSM, R};

    let mut open_brackets: Vec<(char, usize)> = Vec::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for &(index, bracket) in brackets {
        if bracket.is_open {
            if open_brackets.len() == MAX_OPEN_BRACKETS {
                break;
            }
            open_brackets.push((bracket.opening, index));
        } else if let Some(depth) = (open_brackets.iter()).rposition(|it| it.0 == bracket.opening) {
            pairs.push((open_brackets[depth].1, index));
            open_brackets.truncate(depth);
        }
    }
    pairs.sort_unstable();
    let direction_of = |class| match class {
        L => Some(L),
        R | EN | AN => Some(R),
        _ => None,
    };
    let (mut passed_count, mut strong) = (0, base);
    for (open, close) in pairs {
        while passed_count < open {
            strong = direction_of(classes[passed_count]).unwrap_or(strong);
            passed_count += 1;
        }
        let (mut has_base, mut has_other) = (false, false);
        for direction in classes[open + 1..close]
            .iter()
            .filter_map(|it| direction_of(*it))
        {
            has_base = direction == base;
            has_other |= !has_base;
            if has_base {
                break;
            }
        }
        let direction = match (has_base, has_other) {
            (true, _) => base,
            (false, true) => strong,
            (false, false) => continue,
        };
        for bracket in [open, close] {
            classes[bracket] = direction;
            let marks = (original[bracket + 1..].iter()).take_while(|&&class| class == NSM);
            let marks = bracket + 1..bracket + 1 + marks.count();
            classes[marks].fill(direction);
        }
    }
}

/// Нейтральные знаки между текстом одного направления идут с ним, остальные - в направлении строки
/// (N1, N2).
fn resolve_neutrals(classes: &mut [BidiClass], base: BidiClass) {
    use BidiClass::{AN, EN, L, R};

    let direction_of = |class: BidiClass| match class {
        R | EN | AN => R,
        class => class,
    };
    let is_neutral = |class: &BidiClass| !matches!(class, L | R | EN | AN);
    let mut index = 0;
    while index < classes.len() {
        if !is_neutral(&classes[index]) {
            index += 1;
            continue;
        }
        let count = (classes[index..]
            .iter()
            .take_while(|class| is_neutral(class)))
        .count();
        let previous_direction =
            (index.checked_sub(1)).map_or(base, |previous| direction_of(classes[previous]));
        let next_direction =
            (classes.get(index + count)).map_or(base, |&next_class| direction_of(next_class));
        classes[index..index + count].fill(if previous_direction == next_direction {
            previous_direction
        } else {
            base
        });
        index += count;
    }
}

/// Уровень знака класса `class` (I1, I2): нечётный - справа налево.
fn level(class: BidiClass, direction: Direction) -> u8 {
    match (class, direction) {
        (BidiClass::L, Direction::LeftToRight) => 0,
        (BidiClass::R, _) => 1,
        _ => 2,
    }
}

/// Участки одного уровня в порядке символов.
fn runs_of(ends: &[usize], classes: &[BidiClass], direction: Direction) -> Vec<Run> {
    let (mut start, mut passed_count) = (0, 0);
    let same_level =
        classes.chunk_by(|one, next| level(*one, direction) == level(*next, direction));
    same_level
        .map(|run| {
            passed_count += run.len();
            let columns = start..ends[passed_count - 1];
            start = columns.end;

            (columns, level(run[0], direction))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIGNS: [&str; 36] = [
        "a", "ж", "1", "2", "٣", "א", "ב", "ب", "م", " ", " ", "\t", "(", ")", "[", "]", "{", "}",
        "〈", "〉", "-", "+", ".", ",", ":", "$", "%", "!", "漢", "👩", "\u{5c1}", "\u{64b}",
        "\u{301}", "\u{200f}", "\u{200c}", "\u{200d}",
    ];

    #[test]
    fn simple_runs_are_those_of_the_whole_algorithm() {
        let mut seed = 5_usize;
        let mut next = |limit: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);

            (seed >> 33) % limit
        };
        for round in 0..40_000 {
            // В наборе из нескольких знаков чаще встречаются их сочетания.
            let signs: Vec<&str> = (0..2 + round % 8)
                .map(|_| SIGNS[next(SIGNS.len())])
                .collect();
            let text: String = (0..next(24)).map(|_| signs[next(signs.len())]).collect();
            for direction in [Direction::LeftToRight, Direction::RightToLeft] {
                let runs = simple_runs(&text, direction).unwrap();
                assert_eq!(runs, all_runs(&text, direction), "{text:?} {direction:?}");
            }
        }
    }

    /// Ряд перенесённой строки стоит так, как велит общий алгоритм: уровни - от всей строки.
    #[test]
    fn rows_are_those_of_the_whole_algorithm() {
        let mut seed = 7_usize;
        let mut next = |limit: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);

            (seed >> 33) % limit
        };
        let isolates = ["\u{2067}", "\u{2069}", "\u{202b}", "\u{202c}"];
        for round in 0..20_000 {
            let mut signs: Vec<&str> = (0..2 + round % 8)
                .map(|_| SIGNS[next(SIGNS.len())])
                .collect();
            if round % 4 == 0 {
                signs.extend(isolates);
            }
            let text: String = (0..1 + next(24))
                .map(|_| signs[next(signs.len())])
                .collect();
            let starts: Vec<usize> = (text.char_indices().map(|(byte, _)| byte))
                .chain([text.len()])
                .collect();
            let start = next(starts.len() - 1);
            let columns = start..start + 1 + next(starts.len() - start - 1);
            let bytes = starts[columns.start]..starts[columns.end];
            // Невидимый знак в начале ряда `unicode-bidi` относит к началу строки, а не к прошлому ряду.
            let is_visible = |ch: char| {
                use BidiClass::{BN, LRE, LRO, PDF, RLE, RLO};

                !matches!(bidi_class(ch), BN | LRE | LRO | PDF | RLE | RLO)
            };
            if !text[bytes.clone()].starts_with(is_visible) {
                continue;
            }
            for (direction, base) in [
                (Direction::LeftToRight, Level::ltr()),
                (Direction::RightToLeft, Level::rtl()),
            ] {
                let info = BidiInfo::new_with_data_source(&BidiClasses, &text, Some(base));
                let (levels, runs) = info.visual_runs(&info.paragraphs[0], bytes.clone());
                let mut expected: Vec<usize> = Vec::new();
                for run in runs {
                    let mut run_columns: Vec<usize> = (columns.clone())
                        .filter(|&column| run.contains(&starts[column]))
                        .map(|column| column - columns.start)
                        .collect();
                    if levels[run.start].is_rtl() {
                        run_columns.reverse();
                    }
                    expected.extend(run_columns);
                }
                let line_runs = level_runs(&text, direction);
                let row_text = &text[bytes.clone()];
                let mut runs = row_runs(&line_runs, columns.clone(), row_text, direction);
                put_in_visual_order(&mut runs);
                let shown = runs.into_iter().flat_map(|(run, level)| {
                    let mut run_columns: Vec<usize> = run.collect();
                    if level % 2 == 1 {
                        run_columns.reverse();
                    }

                    run_columns
                });
                assert_eq!(shown.collect::<Vec<_>>(), expected, "{text:?} {columns:?}");
            }
        }
    }

    #[test]
    fn deep_brackets_are_paired_as_by_the_whole_algorithm() {
        for depth in [62, 63, 64, 65] {
            let text = format!("{}א{} a{}", "(a".repeat(depth), ")".repeat(depth), "[ב]");
            for direction in [Direction::LeftToRight, Direction::RightToLeft] {
                let runs = simple_runs(&text, direction).unwrap();
                assert_eq!(runs, all_runs(&text, direction), "{depth} {direction:?}");
            }
        }
    }

    #[test]
    fn signs_that_set_the_direction_are_left_to_the_whole_algorithm() {
        let embeddings = '\u{202a}'..='\u{202e}';
        let isolates = '\u{2066}'..='\u{2069}';
        for sign in embeddings.chain(isolates).chain(['\u{2029}']) {
            for text in [format!("a{sign}ב"), format!("ב{sign}a"), format!("{sign}ב")] {
                for direction in [Direction::LeftToRight, Direction::RightToLeft] {
                    assert_eq!(
                        simple_runs(&text, direction),
                        None,
                        "{text:?} {direction:?}"
                    );
                }
            }
        }
    }
}
