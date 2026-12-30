//! Сравнение текстов: изменения по строкам, слова, изменённые внутри строк, и слияние трёх версий.

use std::{borrow::Cow, ops::Range};

use imara_diff::{Algorithm, Diff, InternedInput};

use crate::{Buffer, Snapshot, TextChange, TextPosition, is_word};

/// Одно изменение: строки `old` прежнего текста заменены строками `new` нового. Одна из сторон
/// бывает пустой.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineChange {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
}

impl LineChange {
    pub fn kind(&self) -> ChangeKind {
        match (self.old.is_empty(), self.new.is_empty()) {
            (true, _) => ChangeKind::Added,
            (_, true) => ChangeKind::Deleted,
            _ => ChangeKind::Modified,
        }
    }

    /// Строка нового текста, у которой изменение отмечено: первая изменённая, а у удалённого -
    /// строка перед ним.
    pub fn line(&self) -> usize {
        match self.new.is_empty() {
            true => self.new.start.saturating_sub(1),
            false => self.new.start,
        }
    }
}

/// Строка текста без перевода: тексты с разными переводами строк сравниваются как одинаковые.
#[derive(PartialEq, Eq, Hash, Default)]
struct Line<'a>(Cow<'a, str>);

impl AsRef<[u8]> for Line<'_> {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

/// Текст, строки которого можно сравнить.
pub trait Lines {
    fn count(&self) -> usize;
    /// Строка `index` без перевода строки.
    fn get(&self, index: usize) -> Cow<'_, str>;
    fn all(&self) -> impl Iterator<Item = Cow<'_, str>>;
}

impl Lines for Buffer {
    fn count(&self) -> usize {
        self.line_count()
    }

    fn get(&self, index: usize) -> Cow<'_, str> {
        self.content(index).into()
    }

    fn all(&self) -> impl Iterator<Item = Cow<'_, str>> {
        (self.text.lines()).map(|line| crate::buffer::without_line_break(line).into())
    }
}

impl Lines for Snapshot {
    fn count(&self) -> usize {
        self.line_count()
    }

    fn get(&self, index: usize) -> Cow<'_, str> {
        crate::buffer::without_line_break(self.text.line(index)).into()
    }

    fn all(&self) -> impl Iterator<Item = Cow<'_, str>> {
        (self.text.lines()).map(|line| crate::buffer::without_line_break(line).into())
    }
}

fn changes_of(diff: &Diff) -> Vec<LineChange> {
    let range = |range: Range<u32>| range.start as usize..range.end as usize;

    diff.hunks()
        .map(|hunk| LineChange {
            old: range(hunk.before),
            new: range(hunk.after),
        })
        .collect()
}

/// Изменения от текста `old` к тексту `new` по порядку.
pub fn line_changes(old: &impl Lines, new: &impl Lines) -> Vec<LineChange> {
    let mut input = InternedInput::default();
    input.update_before(old.all().map(Line));
    input.update_after(new.all().map(Line));
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);

    changes_of(&diff)
}

/// Сколько строк добавлено и удалено.
pub fn line_totals(changes: &[LineChange]) -> (usize, usize) {
    let added = changes.iter().map(|change| change.new.len()).sum();
    let deleted = changes.iter().map(|change| change.old.len()).sum();

    (added, deleted)
}

/// Сдвигает изменения вслед за правками `edits` нового текста. Правка внутри изменения или у его
/// края расширяет его; нового изменения из правки не получается: его найдёт следующее сравнение.
pub fn shift_changes(changes: &[LineChange], edits: &[TextChange]) -> Vec<LineChange> {
    let mut shifted_changes = changes.to_vec();
    for edit in edits {
        let (first, last) = (edit.start.line, edit.old_end.line);
        let shifted_line = |line: usize| line - last + edit.new_end.line;
        let mut merged_changes: Vec<LineChange> = Vec::with_capacity(shifted_changes.len());
        for mut change in shifted_changes {
            if change.new.start > last {
                change.new = shifted_line(change.new.start)..shifted_line(change.new.end);
            } else if change.new.end > first {
                let end = shifted_line(change.new.end.max(last + 1));
                change.new = change.new.start.min(first)..end;
            }
            match merged_changes.last_mut() {
                Some(previous) if previous.new.end > change.new.start => {
                    previous.new.end = previous.new.end.max(change.new.end);
                    previous.old.end = change.old.end;
                }
                _ => merged_changes.push(change),
            }
        }
        shifted_changes = merged_changes;
    }

    shifted_changes
}

/// Правка, которая возвращает строкам изменения `change` текста `new` прежний вид из `old`: место
/// от и до и новый текст.
pub fn reverted(
    change: &LineChange,
    old: &impl Lines,
    new: &impl Lines,
) -> (TextPosition, TextPosition, String) {
    let old_lines: Vec<_> = change.old.clone().map(|line| old.get(line)).collect();
    let text = old_lines.join("\n");
    let line_start = |line| TextPosition { line, column: 0 };
    let line_end = |line| TextPosition {
        line,
        column: new.get(line).chars().count(),
    };
    let (start, end) = (change.new.start, change.new.end);
    let is_at_end = end >= new.count();
    match change.kind() {
        ChangeKind::Modified => (line_start(start), line_end(end - 1), text),
        ChangeKind::Deleted if is_at_end => {
            let at = line_end(new.count() - 1);

            (at, at, format!("\n{text}"))
        }
        ChangeKind::Deleted => (line_start(start), line_start(start), format!("{text}\n")),
        ChangeKind::Added if !is_at_end => (line_start(start), line_start(end), text),
        ChangeKind::Added if start > 0 => (line_end(start - 1), line_end(end - 1), text),
        ChangeKind::Added => (line_start(0), line_end(end - 1), text),
    }
}

/// Номер изменения, которое стоит следующим (`step > 0`) или предыдущим от строки `line`, по кругу.
pub fn next_change(changes: &[LineChange], line: usize, step: isize) -> Option<usize> {
    let last = changes.len().checked_sub(1)?;
    let index = match step > 0 {
        true => changes.iter().position(|change| change.line() > line),
        false => changes.iter().rposition(|change| change.line() < line),
    };

    Some(index.unwrap_or(if step > 0 { 0 } else { last }))
}

/// Изменённые части двух строк: символы прежней и символы новой.
pub type WordChanges = (Vec<Range<usize>>, Vec<Range<usize>>);

/// Строки длиннее по словам не сравниваются.
const MAX_WORDS_LINE: usize = 2000;
/// Строки, у которых общего меньше этой доли, - разные: слова в них не отмечаются.
const MIN_COMMON_SHARE: f32 = 0.4;

/// Делит строку на слова, пробелы и отдельные знаки.
fn words(line: &str) -> Vec<&str> {
    let kind = |char: char| (is_word(char), char.is_whitespace());
    let mut words = Vec::new();
    let mut start = 0;
    let mut previous = None;
    for (index, char) in line.char_indices() {
        let is_joined = previous == Some(kind(char)) && kind(char) != (false, false);
        if index > start && !is_joined {
            words.push(&line[start..index]);
            start = index;
        }
        previous = Some(kind(char));
    }
    if start < line.len() {
        words.push(&line[start..]);
    }

    words
}

/// Символы, которые занимают слова `range` из `words`, вместе с соседними изменениями в `ranges`.
fn push_char_range(ranges: &mut Vec<Range<usize>>, words: &[&str], range: Range<usize>) {
    if range.is_empty() {
        return;
    }
    let len = |words: &[&str]| words.iter().map(|word| word.chars().count()).sum::<usize>();
    let start = len(&words[..range.start]);
    let end = start + len(&words[range]);
    ranges.push(start..end);
}

/// Слова, которыми отличаются строки `old` и `new`. Пусто, если строки одинаковы, слишком длинны
/// или почти ни в чём не совпадают: тогда изменена вся строка.
pub fn word_changes(old: &str, new: &str) -> WordChanges {
    let is_long = |line: &str| line.len() > MAX_WORDS_LINE;
    if is_long(old) || is_long(new) {
        return WordChanges::default();
    }
    let (old_words, new_words) = (words(old), words(new));
    let mut input = InternedInput::default();
    input.update_before(old_words.iter().copied());
    input.update_after(new_words.iter().copied());
    let mut diff = Diff::compute(Algorithm::Myers, &input);
    diff.postprocess_no_heuristic(&input);
    let changes = changes_of(&diff);
    let visible_len = |words: &[&str]| {
        let chars = words.iter().flat_map(|word| word.chars());

        chars.filter(|char| !char.is_whitespace()).count()
    };
    let total = visible_len(&old_words) + visible_len(&new_words);
    let changed_count: usize = (changes.iter())
        .map(|change| {
            visible_len(&old_words[change.old.clone()])
                + visible_len(&new_words[change.new.clone()])
        })
        .sum();
    if ((total - changed_count) as f32) < total as f32 * MIN_COMMON_SHARE {
        return WordChanges::default();
    }
    let mut ranges = WordChanges::default();
    for change in changes {
        push_char_range(&mut ranges.0, &old_words, change.old);
        push_char_range(&mut ranges.1, &new_words, change.new);
    }

    ranges
}

/// Правки, которые превращают текст в другой: места и новые тексты с конца к началу, как у
/// `Command::Replace`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextEdits {
    pub edits: Vec<(TextPosition, TextPosition, String)>,
    /// Сколько строк изменено.
    pub line_count: usize,
}

/// Куски длиннее, в байтах, по словам не сравниваются: они заменяются целиком.
const MAX_WORDS_HUNK: usize = 256 << 10;

/// Сдвигает место `position` за слова `words`.
fn advance(position: &mut TextPosition, words: &[&str]) -> TextPosition {
    for char in words.iter().flat_map(|word| word.chars()) {
        *position = match char {
            '\n' => TextPosition {
                line: position.line + 1,
                column: 0,
            },
            _ => TextPosition {
                column: position.column + 1,
                ..*position
            },
        };
    }

    *position
}

/// Правки слов, которые превращают кусок `old`, начатый со строки `first_line`, в `new`.
fn word_edits(
    old: &str,
    new: &str,
    first_line: usize,
) -> Vec<(TextPosition, TextPosition, String)> {
    let (old_words, new_words) = match old.len().max(new.len()) > MAX_WORDS_HUNK {
        true => (vec![old], vec![new]),
        false => (words(old), words(new)),
    };
    let mut input = InternedInput::default();
    input.update_before(old_words.iter().copied());
    input.update_after(new_words.iter().copied());
    let mut diff = Diff::compute(Algorithm::Myers, &input);
    diff.postprocess_no_heuristic(&input);
    let mut position = TextPosition {
        line: first_line,
        column: 0,
    };
    let mut passed_end = 0;
    let edits = changes_of(&diff).into_iter().map(|change| {
        let start = advance(&mut position, &old_words[passed_end..change.old.start]);
        let end = advance(&mut position, &old_words[change.old.clone()]);
        passed_end = change.old.end;

        (start, end, new_words[change.new].concat())
    });

    edits.collect()
}

/// Чем отличается текст `new` от `old`: правки не больше изменённых слов, поэтому курсор и выделение
/// остаются у своего текста. Переводы строк не сравниваются.
pub fn text_edits(old: &Snapshot, new: &str) -> TextEdits {
    let new = Buffer::decoded(old.path(), new.as_bytes(), Some(crate::FileEncoding::UTF8));
    let changes = line_changes(old, &new);
    let old_count = old.line_count();
    let line_end = |line: usize| TextPosition {
        line,
        column: old.get(line).chars().count(),
    };
    let line_start = |line| TextPosition { line, column: 0 };
    let mut edits = Vec::new();
    for change in &changes {
        let old_lines: Vec<_> = change.old.clone().map(|line| old.get(line)).collect();
        let new_lines: Vec<_> = change.new.clone().map(|line| new.get(line)).collect();
        let new_text = new_lines.join("\n");
        let (first, end) = (change.old.start, change.old.end);
        match (change.kind(), end < old_count) {
            (ChangeKind::Modified, _) => {
                edits.extend(word_edits(&old_lines.join("\n"), &new_text, first));
            }
            (ChangeKind::Added, true) => {
                edits.push((line_start(first), line_start(first), new_text + "\n"));
            }
            (ChangeKind::Added, false) => {
                let end = line_end(old_count - 1);
                edits.push((end, end, format!("\n{new_text}")));
            }
            (ChangeKind::Deleted, true) => {
                edits.push((line_start(first), line_start(end), String::new()));
            }
            (ChangeKind::Deleted, false) => {
                let start = first.checked_sub(1).map_or(line_start(0), line_end);
                edits.push((start, line_end(old_count - 1), String::new()));
            }
        }
    }
    edits.reverse();
    let changed_lines = changes.iter().map(|it| it.old.len().max(it.new.len()));

    TextEdits {
        edits,
        line_count: changed_lines.sum(),
    }
}

/// Чьё изменение в куске слитого текста.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeKind {
    /// Строки одинаковы во всех версиях.
    Unchanged,
    Ours,
    Theirs,
    /// Обе стороны сделали одно и то же.
    Both,
    Conflict,
}

/// Идущие подряд строки трёх версий с одной судьбой.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeBlock {
    pub kind: MergeKind,
    pub base: Range<usize>,
    pub ours: Range<usize>,
    pub theirs: Range<usize>,
}

/// Изменения одной стороны, которые ещё не разобраны.
struct Side<'a> {
    changes: std::iter::Peekable<std::slice::Iter<'a, LineChange>>,
    /// Насколько строки стороны сдвинуты от общего предка после разобранных изменений.
    shift: isize,
}

impl<'a> Side<'a> {
    fn new(changes: &'a [LineChange]) -> Self {
        Side {
            changes: changes.iter().peekable(),
            shift: 0,
        }
    }

    fn next_start(&mut self) -> Option<usize> {
        self.changes.peek().map(|change| change.old.start)
    }

    /// Берёт изменения, которые начинаются не дальше `end`, и сдвигает `end` за их концы.
    /// `false` - таких нет.
    fn take_touching(&mut self, end: &mut usize) -> bool {
        let mut is_taken = false;
        while let Some(change) = self.changes.next_if(|change| change.old.start <= *end) {
            *end = change.old.end.max(*end);
            self.shift += change.new.len() as isize - change.old.len() as isize;
            is_taken = true;
        }

        is_taken
    }

    fn line(&self, base_line: usize) -> usize {
        base_line.saturating_add_signed(self.shift)
    }
}

/// Сливает версии `ours` и `theirs` с общим предком `base`. Куски идут подряд и покрывают все три
/// текста.
pub fn merge(base: &impl Lines, ours: &impl Lines, theirs: &impl Lines) -> Vec<MergeBlock> {
    let (our_changes, their_changes) = (line_changes(base, ours), line_changes(base, theirs));
    let (mut our_side, mut their_side) = (Side::new(&our_changes), Side::new(&their_changes));
    let mut blocks = Vec::new();
    // Конец разобранного: в предке, у нас и у них.
    let mut done = (0, 0, 0);
    let mut push = |kind, ends: (usize, usize, usize)| {
        let block = MergeBlock {
            kind,
            base: done.0..ends.0,
            ours: done.1..ends.1,
            theirs: done.2..ends.2,
        };
        done = ends;
        if !(block.base.is_empty() && block.ours.is_empty() && block.theirs.is_empty()) {
            blocks.push(block);
        }
    };
    loop {
        let next_starts = [our_side.next_start(), their_side.next_start()];
        let Some(start) = next_starts.into_iter().flatten().min() else {
            break;
        };
        push(
            MergeKind::Unchanged,
            (start, our_side.line(start), their_side.line(start)),
        );
        let (first_ours, first_theirs) = (our_side.line(start), their_side.line(start));
        let mut end = start;
        let (mut has_ours, mut has_theirs) = (false, false);
        loop {
            let is_ours_taken = our_side.take_touching(&mut end);
            let is_theirs_taken = their_side.take_touching(&mut end);
            has_ours |= is_ours_taken;
            has_theirs |= is_theirs_taken;
            if !is_ours_taken && !is_theirs_taken {
                break;
            }
        }
        let ends = (end, our_side.line(end), their_side.line(end));
        if !(has_ours && has_theirs) {
            let kind = match has_ours {
                true => MergeKind::Ours,
                false => MergeKind::Theirs,
            };
            push(kind, ends);
            continue;
        }
        // Общее начало и общий конец двух изменений спором не являются.
        let (our_lines, their_lines) = (first_ours..ends.1, first_theirs..ends.2);
        let is_same =
            |our_line: usize, their_line: usize| ours.get(our_line) == theirs.get(their_line);
        let head = (our_lines.clone().zip(their_lines.clone()))
            .take_while(|&(our_line, their_line)| is_same(our_line, their_line))
            .count();
        if head == our_lines.len() && head == their_lines.len() {
            push(MergeKind::Both, ends);
            continue;
        }
        let rest = (our_lines.start + head..our_lines.end)
            .rev()
            .zip((their_lines.start + head..their_lines.end).rev());
        let tail = rest
            .take_while(|&(our_line, their_line)| is_same(our_line, their_line))
            .count();
        push(
            MergeKind::Both,
            (start, first_ours + head, first_theirs + head),
        );
        push(MergeKind::Conflict, (end, ends.1 - tail, ends.2 - tail));
        push(MergeKind::Both, ends);
    }
    let ends = (base.count(), ours.count(), theirs.count());
    push(MergeKind::Unchanged, ends);

    blocks
}

/// Номер строки `line` нового текста в прежнем; `None` - строка новая.
pub fn old_line(changes: &[LineChange], line: usize) -> Option<usize> {
    let index = changes.partition_point(|change| change.new.end <= line);
    if changes
        .get(index)
        .is_some_and(|change| change.new.contains(&line))
    {
        return None;
    }
    let (old_end, new_end) = match index.checked_sub(1) {
        Some(index) => (changes[index].old.end, changes[index].new.end),
        None => (0, 0),
    };

    Some(line - new_end + old_end)
}

/// Где в новом тексте строка `line` прежнего. Строке, которую заменили, отвечает строка на её месте.
pub fn new_line(changes: &[LineChange], line: usize) -> usize {
    let index = changes.partition_point(|change| change.old.end <= line);
    if let Some(change) = changes.get(index).filter(|it| it.old.start <= line) {
        let last_offset = change.new.len().saturating_sub(1);

        return change.new.start + (line - change.old.start).min(last_offset);
    }

    boundary_after(changes, index, line)
}

/// Место границы `line` прежнего текста в новом, если перед ней кончились `index` изменений.
fn boundary_after(changes: &[LineChange], index: usize, line: usize) -> usize {
    match index.checked_sub(1).map(|index| &changes[index]) {
        Some(change) => line - change.old.end + change.new.end,
        None => line,
    }
}

/// Строки прежнего текста, которые развернули среди неизменённых. Прежний текст правки не меняют,
/// поэтому развёрнутое остаётся развёрнутым, даже когда правка разделила кусок без изменений или
/// соединила его с соседним.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExpandedLines(Vec<Range<usize>>);

impl From<Vec<Range<usize>>> for ExpandedLines {
    fn from(ranges: Vec<Range<usize>>) -> Self {
        ExpandedLines(ranges)
    }
}

impl ExpandedLines {
    pub fn ranges(&self) -> &[Range<usize>] {
        &self.0
    }

    /// Те же строки в другом прежнем тексте; `changes` - изменения от того, к которому они
    /// относились, к нему. Строки, вставленные посреди развёрнутых, тоже развёрнуты, а от удалённых
    /// ничего не остаётся.
    pub fn moved(&self, changes: &[LineChange]) -> Self {
        let moved_range = |range: &Range<usize>| {
            let index = changes.partition_point(|change| change.old.end <= range.start);
            let start = match changes.get(index).filter(|it| it.old.start <= range.start) {
                Some(change) => change.new.start,
                None => boundary_after(changes, index, range.start),
            };
            let index = changes.partition_point(|change| change.old.start < range.end);
            let last = index.checked_sub(1).map(|index| &changes[index]);
            let end = match last.filter(|change| change.old.end > range.end) {
                Some(change) => change.new.end,
                None => boundary_after(changes, index, range.end),
            };

            start..end
        };
        let ranges = self.0.iter().map(moved_range);

        ExpandedLines(ranges.filter(|range| !range.is_empty()).collect())
    }

    pub fn insert(&mut self, lines: Range<usize>) {
        self.0.push(lines);
    }

    /// Развернули ли хоть одну из строк `lines`.
    pub fn overlaps(&self, lines: &Range<usize>) -> bool {
        (self.0.iter()).any(|expanded| expanded.start < lines.end && lines.start < expanded.end)
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Длинные куски нового текста из `line_count` строк без изменений: видимая строка перед скрытыми и
/// последняя скрытая. Вокруг каждого изменения видно `context` строк.
pub fn unchanged_folds(
    changes: &[LineChange],
    line_count: usize,
    context: usize,
) -> Vec<(usize, usize)> {
    /// Меньше строк прятать незачем.
    const MIN_HIDDEN: usize = 4;
    // Перед скрытыми всегда видна строка: на ней держится свёртка.
    let firsts = [1]
        .into_iter()
        .chain((changes.iter()).map(|change| (change.new.end + context).max(1)));
    let lasts = (changes.iter())
        .map(|change| change.new.start.saturating_sub(context))
        .chain([line_count]);
    let folds = (firsts.zip(lasts))
        .filter(|(first, last)| *last >= first + MIN_HIDDEN)
        .map(|(first, last)| (first - 1, last - 1));

    folds.collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::Command;

    fn text(text: &str) -> Snapshot {
        Buffer::decoded(Path::new("a"), text.as_bytes(), None).snapshot()
    }

    fn change(old: Range<usize>, new: Range<usize>) -> LineChange {
        LineChange { old, new }
    }

    /// Правки `text_edits`, сделанные одной командой, дают новый текст, а курсор остаётся у своего
    /// слова.
    #[test]
    fn expanded_lines_follow_the_text_they_stand_in() {
        let old: String = (0..20).map(|line| format!("строка {line}\n")).collect();
        let snapshot = |text: &str| Buffer::decoded(Path::new("a"), text.as_bytes(), None);
        let moved = |new: &str, lines: Range<usize>| {
            let changes = line_changes(&snapshot(&old), &snapshot(new));

            ExpandedLines(vec![lines]).moved(&changes).0.pop()
        };
        assert_eq!(moved(&old, 5..10), Some(5..10));
        assert_eq!(moved(&format!("раз\nдва\n{old}"), 5..10), Some(7..12));
        assert_eq!(moved(&old.replace("строка 2\n", ""), 5..10), Some(4..9));
        // Ниже развёрнутого.
        assert_eq!(moved(&old.replace("строка 15\n", ""), 5..10), Some(5..10));
        // Вставка у самых краёв в развёрнутое не входит, а посреди него - входит.
        assert_eq!(
            moved(&old.replace("строка 5\n", "новая\nстрока 5\n"), 5..10),
            Some(6..11)
        );
        assert_eq!(
            moved(&old.replace("строка 9\n", "строка 9\nновая\n"), 5..10),
            Some(5..10)
        );
        assert_eq!(
            moved(&old.replace("строка 7\n", "строка 7\nновая\n"), 5..10),
            Some(5..11)
        );
        let without: String = (0..20)
            .filter(|line| !(4..11).contains(line))
            .map(|line| format!("строка {line}\n"))
            .collect();
        assert_eq!(moved(&without, 5..10), None);
    }

    #[test]
    fn line_is_found_in_the_new_text() {
        let changes = [
            LineChange {
                old: 2..2,
                new: 2..5,
            },
            LineChange {
                old: 6..9,
                new: 9..10,
            },
            LineChange {
                old: 12..14,
                new: 13..13,
            },
        ];
        for (old, new) in [
            (0, 0),
            (1, 1),
            (2, 5),
            (5, 8),
            (6, 9),
            (8, 9),
            (9, 10),
            (12, 13),
            (14, 13),
            (15, 14),
        ] {
            assert_eq!(new_line(&changes, old), new, "{old}");
        }
    }

    #[test]
    fn text_edits_make_the_new_text_and_keep_the_caret() {
        let cases = [
            ("fn a(){x}\n", "fn a() {\n    x\n}\n"),
            ("а\nб\nв\n", "а\nв\n"),
            ("а\nб", "а"),
            ("а", "а\nб\n"),
            ("", "а\n"),
            ("а\n", ""),
            ("а\n\n\nб\n", "а\nб\nв\n"),
            ("один  два\nтри\n", "один два\nтри\nчетыре"),
        ];
        for (old, new) in cases {
            let mut editor =
                crate::Editor::new(Buffer::decoded(Path::new("a"), old.as_bytes(), None));
            let found = text_edits(&editor.buffer().snapshot(), new);
            editor.apply(Command::ReplaceElsewhere(found.edits));
            assert_eq!(editor.buffer().snapshot().text(), new, "{old:?}");
            editor.apply(Command::Undo);
            assert_eq!(editor.buffer().snapshot().text(), old, "одна отмена");
        }
        let old = "fn a(){let  b=1;let c=2;}\n";
        let mut editor = crate::Editor::new(Buffer::decoded(Path::new("a"), old.as_bytes(), None));
        let column = old.find("c=2").unwrap();
        editor.apply(Command::SetCaret {
            caret_position: TextPosition { line: 0, column },
            select: false,
        });
        let new = "fn a() {\n    let b = 1;\n    let c = 2;\n}\n";
        let found = text_edits(&editor.buffer().snapshot(), new);
        assert_eq!(found.line_count, 4);
        editor.apply(Command::ReplaceElsewhere(found.edits));
        let caret = editor.caret_position();
        assert_eq!((caret.line, caret.column), (2, 8), "перед \"c\"");
    }

    #[test]
    fn text_edits_do_not_touch_other_line_breaks() {
        let found = text_edits(&text("а\r\nб \r\n"), "а\nб\n");
        let place = |column| TextPosition { line: 1, column };
        assert_eq!(found.edits, [(place(1), place(2), String::new())]);
    }

    #[test]
    fn changes_name_the_lines_of_both_texts() {
        let changes = |old: &str, new: &str| line_changes(&text(old), &text(new));
        assert!(changes("а\nб\n", "а\nб\n").is_empty());
        assert_eq!(
            changes("а\nб\nв\nг\nд\n", "а\nБ\nв\nд\nе\n"),
            [change(1..2, 1..2), change(3..4, 3..3), change(5..5, 4..5)]
        );
        assert_eq!(changes("", "а\n"), [change(0..0, 0..1)]);
        let kinds: Vec<_> = (changes("а\nб\nв\nг\nд\n", "а\nБ\nв\nд\nе\n").iter())
            .map(LineChange::kind)
            .collect();
        assert_eq!(
            kinds,
            [ChangeKind::Modified, ChangeKind::Deleted, ChangeKind::Added]
        );
    }

    #[test]
    fn line_breaks_of_another_kind_are_not_a_change() {
        assert!(line_changes(&text("а\r\nб\r\n"), &text("а\nб\n")).is_empty());
        assert_eq!(line_changes(&text("а"), &text("а\n")), [change(1..1, 1..2)]);
    }

    #[test]
    fn added_function_is_shown_whole() {
        let old = "fn a() {\n    x();\n}\n";
        let new = "fn a() {\n    x();\n}\n\nfn b() {\n    x();\n}\n";
        assert_eq!(line_changes(&text(old), &text(new)), [change(3..3, 3..7)]);
    }

    /// Изменённые части двух строк словами.
    fn changed_words(old: &str, new: &str) -> (Vec<String>, Vec<String>) {
        let part = |line: &str, range: &Range<usize>| {
            line.chars().skip(range.start).take(range.len()).collect()
        };
        let (old_ranges, new_ranges) = word_changes(old, new);

        (
            old_ranges.iter().map(|range| part(old, range)).collect(),
            new_ranges.iter().map(|range| part(new, range)).collect(),
        )
    }

    #[test]
    fn words_are_compared_inside_similar_lines_only() {
        let (old, new) = changed_words(
            "        $this->store->forget($session->id());",
            "        $this->tokens->revokeAll($session->userId());",
        );
        assert_eq!(old, ["store", "forget", "id"]);
        assert_eq!(new, ["tokens", "revokeAll", "userId"]);
        let different = changed_words(
            "        return config('session.lifetime') * 60;",
            "        return $user->isAdmin()",
        );
        assert_eq!(different, (vec![], vec![]));
        let long = "а ".repeat(MAX_WORDS_LINE);
        assert_eq!(word_changes(&long, &format!("{long}б")), Default::default());
        assert_eq!(
            changed_words("при вет", "при  вет"),
            (vec![" ".into()], vec!["  ".into()])
        );
    }

    fn edit(start: usize, old_end: usize, new_end: usize) -> TextChange {
        let point = |line| crate::EditPoint {
            line,
            byte: 0,
            utf16: 0,
            chars: 0,
        };

        TextChange {
            from: 0,
            start: point(start),
            old_end: point(old_end),
            new_end: point(new_end),
            bytes: crate::ByteChange {
                start: 0,
                old_end: 0,
                new_end: 0,
            },
        }
    }

    #[test]
    fn changes_move_with_the_edits_of_the_text() {
        let changes = [change(1..2, 1..2), change(5..7, 5..5), change(9..9, 7..9)];
        assert_eq!(
            shift_changes(&changes, &[edit(3, 3, 5)]),
            [change(1..2, 1..2), change(5..7, 7..7), change(9..9, 9..11)]
        );
        // Набор в самом изменении: оно остаётся на месте или растёт.
        assert_eq!(shift_changes(&changes, &[edit(1, 1, 1)]), changes);
        assert_eq!(
            shift_changes(&changes, &[edit(8, 8, 9)])[2],
            change(9..9, 7..10)
        );
        // Удалено всё от первого изменения до середины последнего.
        assert_eq!(
            shift_changes(&changes, &[edit(1, 8, 1)]),
            [change(1..9, 1..2)]
        );
    }

    #[test]
    fn reverted_change_gives_the_old_text_back() {
        for (old, new) in [
            ("а\nб\nв", "а\nБ\nв"),
            ("а\nб\nв", "а\nв"),
            ("а\nб\nв", "а\nб"),
            ("а\nб", "0\nа\nб"),
            ("а\nб", "а\nб\nв\nг"),
            ("а\nб\n", "а\n1\n2\nб\n"),
            ("", "а\nб"),
            ("а\nб", ""),
        ] {
            let (old_text, new_text) = (text(old), text(new));
            let changes = line_changes(&old_text, &new_text);
            assert_eq!(changes.len(), 1, "{old:?} {new:?}");
            let edit = reverted(&changes[0], &old_text, &new_text);
            let mut editor =
                crate::Editor::new(Buffer::decoded(Path::new("a"), new.as_bytes(), None));
            editor.apply(Command::Replace(vec![edit]));
            assert_eq!(editor.buffer().snapshot().text(), old, "{new:?}");
        }
    }

    #[test]
    fn next_change_goes_in_a_circle() {
        let changes = [change(2..3, 2..5), change(9..10, 11..11)];
        assert_eq!(next_change(&changes, 0, 1), Some(0));
        assert_eq!(next_change(&changes, 3, 1), Some(1));
        assert_eq!(next_change(&changes, 10, 1), Some(0));
        assert_eq!(next_change(&changes, 10, -1), Some(0));
        assert_eq!(next_change(&changes, 2, -1), Some(1));
        assert_eq!(next_change(&[], 2, 1), None);
    }

    /// Куски слияния: вид и строки каждой версии.
    fn merge_parts(
        base: &str,
        ours: &str,
        theirs: &str,
    ) -> Vec<(MergeKind, String, String, String)> {
        let texts = [base, ours, theirs].map(text);
        let part = |text: &Snapshot, range: Range<usize>| {
            range
                .map(|line| text.line(line))
                .collect::<Vec<_>>()
                .join("|")
        };

        merge(&texts[0], &texts[1], &texts[2])
            .into_iter()
            .map(|block| {
                (
                    block.kind,
                    part(&texts[0], block.base),
                    part(&texts[1], block.ours),
                    part(&texts[2], block.theirs),
                )
            })
            .collect()
    }

    #[test]
    fn changes_of_the_two_sides_are_merged_apart() {
        let blocks = merge_parts("1\n2\n3\n4\n5", "1\nдва\n3\n4\n5", "1\n2\n3\n4\n4а\n5");
        let block = |kind, base: &str, ours: &str, theirs: &str| {
            (kind, base.into(), ours.into(), theirs.into())
        };
        assert_eq!(
            blocks,
            [
                block(MergeKind::Unchanged, "1", "1", "1"),
                block(MergeKind::Ours, "2", "два", "2"),
                block(MergeKind::Unchanged, "3|4", "3|4", "3|4"),
                block(MergeKind::Theirs, "", "", "4а"),
                block(MergeKind::Unchanged, "5", "5", "5"),
            ]
        );
    }

    #[test]
    fn conflict_keeps_only_what_the_sides_disagree_about() {
        let blocks = merge_parts("1\n2\n3\n4", "1\nа\nб\nв\n4", "1\nа\nг\nв\n4");
        let kinds: Vec<_> = blocks.iter().map(|block| block.0).collect();
        assert_eq!(
            kinds,
            [
                MergeKind::Unchanged,
                MergeKind::Both,
                MergeKind::Conflict,
                MergeKind::Both,
                MergeKind::Unchanged
            ]
        );
        let (_, base, ours, theirs) = &blocks[2];
        assert_eq!(
            (base.as_str(), ours.as_str(), theirs.as_str()),
            ("2|3", "б", "г")
        );
        let same = merge_parts("1\n2", "1\nа", "1\nа");
        assert_eq!(same[1].0, MergeKind::Both);
    }

    #[test]
    fn deletion_against_an_edit_is_a_conflict() {
        let blocks = merge_parts("1\n2\n3", "1\n3", "1\nдва\n3");
        assert_eq!(blocks[1].0, MergeKind::Conflict);
        assert_eq!((blocks[1].2.as_str(), blocks[1].3.as_str()), ("", "два"));
    }

    /// Куски покрывают все строки каждой версии по порядку и без пропусков.
    #[test]
    fn blocks_cover_all_three_texts() {
        let lines = |seed: usize| -> String {
            (0..40usize)
                .filter(|line| !(line * seed).is_multiple_of(7))
                .map(|line| match (line + seed).is_multiple_of(5) {
                    true => format!("{line} {seed}\n"),
                    false => format!("{line}\n"),
                })
                .collect()
        };
        for seed in 1..60 {
            let (base, ours, theirs) =
                (text(&lines(1)), text(&lines(seed)), text(&lines(seed + 3)));
            let blocks = merge(&base, &ours, &theirs);
            let mut ends = (0, 0, 0);
            for block in &blocks {
                let starts = (block.base.start, block.ours.start, block.theirs.start);
                assert_eq!(starts, ends, "{seed}");
                ends = (block.base.end, block.ours.end, block.theirs.end);
            }
            let counts = (base.line_count(), ours.line_count(), theirs.line_count());
            assert_eq!(ends, counts, "{seed}");
        }
    }

    #[test]
    fn old_numbers_and_unchanged_lines_go_around_the_changes() {
        let change = |old, new| LineChange { old, new };
        let changes = [change(10..11, 10..12), change(20..23, 21..21)];
        let numbers = [0, 9, 10, 11, 12, 20, 21].map(|line| old_line(&changes, line));
        let expected = [Some(0), Some(9), None, None, Some(11), Some(19), Some(23)];
        assert_eq!(numbers, expected);
        assert_eq!(unchanged_folds(&changes, 40, 3), [(0, 6), (23, 39)]);
        assert_eq!(unchanged_folds(&changes, 25, 1), [(0, 8), (12, 19)]);
        assert_eq!(unchanged_folds(&[], 0, 3), []);
    }

    /// Удалённое стоит у края текста: рядом с ним видно столько же строк, сколько вокруг любого
    /// изменения.
    #[test]
    fn removal_at_the_edge_of_the_text_keeps_its_context() {
        assert_eq!(unchanged_folds(&[change(0..2, 0..0)], 40, 3), [(2, 39)]);
        assert_eq!(unchanged_folds(&[change(40..42, 40..40)], 40, 3), [(0, 36)]);
    }
}
