//! Правки между прежним и нынешним текстом в байтах: переводят места прежнего разбора в нынешний
//! текст и обратно.

use std::ops::Range;

use pepe_core::ByteChange;

/// Один заменённый кусок: `old` - в прежнем тексте, `new` - в нынешнем.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ByteEdit {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

/// Заменённые куски по порядку; между ними есть хотя бы один прежний байт.
#[derive(Debug, Default)]
pub(super) struct ByteEdits(Vec<ByteEdit>);

impl ByteEdits {
    /// Сводит правки, идущие друг за другом, в куски между первым и последним текстом.
    pub fn new(changes: &[ByteChange]) -> Self {
        let mut edits = Self::default();
        for change in changes {
            edits.push(*change);
        }

        edits
    }

    fn push(&mut self, change: ByteChange) {
        let edits = &mut self.0;
        let first = edits.partition_point(|edit| edit.new.end < change.start);
        let end_index = edits.partition_point(|edit| edit.new.start <= change.old_end);
        let previous_end = |index: usize| match index {
            0 => (0, 0),
            index => (edits[index - 1].old.end, edits[index - 1].new.end),
        };
        // Место между кусками отстоит от конца предыдущего одинаково в обоих текстах.
        let in_old_text = |byte: usize, index: usize| {
            let (old_end, new_end) = previous_end(index);

            byte - new_end + old_end
        };
        let (start, old_start) = match edits.get(first) {
            Some(edit) if first < end_index && edit.new.start <= change.start => {
                (edit.new.start, edit.old.start)
            }
            _ => (change.start, in_old_text(change.start, first)),
        };
        let (end, old_end) = match edits[first..end_index].last() {
            Some(edit) if edit.new.end >= change.old_end => (edit.new.end, edit.old.end),
            _ => (change.old_end, in_old_text(change.old_end, end_index)),
        };
        let shift = |byte: usize| byte - change.old_end + change.new_end;
        let merged_edit = ByteEdit {
            old: old_start..old_end,
            new: start..shift(end),
        };
        for edit in &mut edits[end_index..] {
            edit.new = shift(edit.new.start)..shift(edit.new.end);
        }
        edits.splice(first..end_index, [merged_edit]);
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &ByteEdit> {
        self.0.iter()
    }

    /// Участок прежнего текста на своём месте в нынешнем и сохранились ли оба его края. Край внутри
    /// заменённого куска переходит на край куска.
    pub fn to_new(&self, range: Range<usize>) -> (Range<usize>, bool) {
        let shifted_byte = |byte: usize, next: usize| match next.checked_sub(1) {
            Some(index) => byte - self.0[index].old.end + self.0[index].new.end,
            None => byte,
        };
        let next = self.0.partition_point(|edit| edit.old.end <= range.start);
        let (start, is_start_kept) = match self.0.get(next) {
            Some(edit) if edit.old.start < range.start => (edit.new.start, false),
            _ => (shifted_byte(range.start, next), true),
        };
        let next = self.0.partition_point(|edit| edit.old.end < range.end);
        let (end, is_end_kept) = match self.0.get(next) {
            Some(edit) if edit.old.start < range.end => (edit.new.end, edit.old.end == range.end),
            _ => (shifted_byte(range.end, next), true),
        };

        (start..end.max(start), is_start_kept && is_end_kept)
    }

    /// Участок прежнего текста, на месте которого стоит участок нынешнего; задетые им куски входят
    /// целиком.
    pub fn to_old(&self, range: Range<usize>) -> Range<usize> {
        let shifted_byte = |byte: usize, next: usize| match next.checked_sub(1) {
            Some(index) => byte - self.0[index].new.end + self.0[index].old.end,
            None => byte,
        };
        let next = self.0.partition_point(|edit| edit.new.end < range.start);
        let start = match self.0.get(next) {
            Some(edit) if edit.new.start <= range.start => edit.old.start,
            _ => shifted_byte(range.start, next),
        };
        let next = self.0.partition_point(|edit| edit.new.start <= range.end);
        let end = match next.checked_sub(1).map(|index| &self.0[index]) {
            Some(edit) if edit.new.end >= range.end => edit.old.end,
            _ => shifted_byte(range.end, next),
        };

        start..end
    }
}

/// Объединяет участки, которые пересекаются или соприкасаются, и ставит их по порядку.
pub(super) fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|range| range.start);
    let mut merged_ranges: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        match merged_ranges.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged_ranges.push(range),
        }
    }

    merged_ranges
}

/// Задевает ли участок `range` один из участков `ranges`, идущих по порядку; соприкосновения
/// достаточно.
pub(super) fn touches(ranges: &[Range<usize>], range: &Range<usize>) -> bool {
    let next = ranges.partition_point(|other| other.end < range.start);

    ranges
        .get(next)
        .is_some_and(|other| other.start <= range.end)
}

/// Участки, которые есть только среди `ranges` или только среди `others`. Внутри каждого списка они
/// идут по порядку и не пересекаются.
pub(super) fn differences(ranges: &[Range<usize>], others: &[Range<usize>]) -> Vec<Range<usize>> {
    let edges = (ranges.iter().chain(others)).flat_map(|range| [range.start, range.end]);
    let mut edges: Vec<usize> = edges.collect();
    edges.sort_unstable();
    // На каждом краю место либо выходит из одного списка, либо входит в него.
    let (pairs, _) = edges.as_chunks::<2>();

    (pairs.iter().map(|&[start, end]| start..end))
        .filter(|range| !range.is_empty())
        .collect()
}

/// Части участка `range`, которые лежат в участках `ranges`, идущих по порядку без пересечений.
pub(super) fn clip(
    range: Range<usize>,
    ranges: &[Range<usize>],
) -> impl Iterator<Item = Range<usize>> {
    let first = ranges.partition_point(|other| other.end <= range.start);
    let touched = ranges[first..].iter();

    (touched.take_while(move |other| other.start < range.end))
        .map(move |other| other.start.max(range.start)..other.end.min(range.end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(start: usize, old_end: usize, new_end: usize) -> ByteChange {
        ByteChange {
            start,
            old_end,
            new_end,
        }
    }

    /// Правит текст по кускам и сверяет: вне кусков тексты равны.
    #[test]
    fn edits_turn_the_old_text_into_the_new() {
        let old_text: Vec<u32> = (0..40).collect();
        let changes = [
            change(10, 12, 15),
            change(30, 30, 31),
            change(5, 5, 7),
            change(16, 20, 16),
            change(0, 1, 0),
            change(33, 35, 40),
            change(12, 34, 13),
        ];
        for count in 0..=changes.len() {
            let (mut text, mut next_value) = (old_text.clone(), 100);
            for change in &changes[..count] {
                let inserted: Vec<u32> = (change.start..change.new_end)
                    .map(|_| {
                        next_value += 1;
                        next_value
                    })
                    .collect();
                text.splice(change.start..change.old_end, inserted);
            }
            let edits = ByteEdits::new(&changes[..count]);
            let mut result = old_text.clone();
            for edit in edits.iter().rev() {
                result.splice(edit.old.clone(), text[edit.new.clone()].iter().copied());
            }
            assert_eq!(result, text, "{count}: {edits:?}");
            for (byte, value) in old_text.iter().enumerate() {
                if edits.iter().any(|edit| edit.old.contains(&byte)) {
                    assert!(!text.contains(value), "{count}, {byte}");
                    continue;
                }
                let (range, is_kept) = edits.to_new(byte..byte + 1);
                assert!(is_kept, "{count}, {byte}");
                assert_eq!(text[range.clone()], [*value], "{count}, {byte}");
                let old_range = edits.to_old(range);
                assert!(old_range.contains(&byte), "{count}, {byte}: {old_range:?}");
            }
        }
    }

    #[test]
    fn ranges_around_an_edit_grow_and_shift_with_it() {
        let edits = ByteEdits::new(&[change(10, 12, 15)]);
        assert_eq!(edits.to_new(3..20), (3..23, true));
        assert_eq!(edits.to_new(3..10), (3..10, true));
        assert_eq!(edits.to_new(12..14), (15..17, true));
        assert_eq!(edits.to_new(11..14), (10..17, false));
        assert_eq!(edits.to_new(3..11), (3..15, false));
        assert_eq!(edits.to_old(10..15), 10..12);
        assert_eq!(edits.to_old(12..20), 10..17);
        assert_eq!(edits.to_old(2..11), 2..12);
        assert_eq!(edits.to_old(2..5), 2..5);
    }

    #[test]
    fn touching_ranges_are_merged() {
        let ranges = merge_ranges(vec![8..9, 1..3, 3..5, 2..4]);
        assert_eq!(ranges, [1..5, 8..9]);
        assert!(touches(&ranges, &(5..6)) && touches(&ranges, &(0..1)));
        assert!(!touches(&ranges, &(6..7)) && !touches(&ranges, &(10..11)));
    }

    #[test]
    fn differences_are_covered_by_one_of_the_lists() {
        assert_eq!(
            differences(&[0..4, 6..9], &[2..7, 8..9]),
            [0..2, 4..6, 7..8]
        );
        assert_eq!(
            differences(&[0..4, 6..9], &[0..4, 6..9]),
            [] as [Range<usize>; 0]
        );
        assert_eq!(differences(&[0..4, 6..9], &[]), [0..4, 6..9]);
    }

    #[test]
    fn range_is_clipped_by_others() {
        let clipped = |range| clip(range, &[2..4, 4..6, 9..12]).collect::<Vec<_>>();
        assert_eq!(clipped(3..10), [3..4, 4..6, 9..10]);
        assert_eq!(clipped(6..9), [] as [Range<usize>; 0]);
        assert_eq!(clipped(0..2), [] as [Range<usize>; 0]);
        assert_eq!(clipped(0..20), [2..4, 4..6, 9..12]);
    }
}
