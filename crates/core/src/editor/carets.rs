//! Несколько курсоров: их добавление и слияние пересекающихся, применение команды к каждому курсору
//! одним шагом отмены, курсоры на соседних строках и на вхождениях выделенного.

use std::{collections::HashSet, sync::Arc};

use super::{Editor, Motion};
use crate::{buffer::TextPosition, word::is_word};

/// Курсор и второй край его выделения. Без выделения они совпадают.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaretRange {
    pub anchor: TextPosition,
    pub position: TextPosition,
}

impl CaretRange {
    pub fn has_selection(&self) -> bool {
        self.anchor != self.position
    }

    /// Начало и конец выделения.
    pub fn bounds(&self) -> (TextPosition, TextPosition) {
        (
            self.position.min(self.anchor),
            self.position.max(self.anchor),
        )
    }
}

/// Начало и конец куска текста.
type TextRange = (TextPosition, TextPosition);

/// Курсор: место, второй край выделения и колонка, к которой он стремится при движении по строкам.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Caret {
    pub(super) position: TextPosition,
    pub(super) anchor: TextPosition,
    pub(super) goal_column: usize,
}

impl Caret {
    fn at(position: TextPosition) -> Self {
        Self {
            position,
            anchor: position,
            goal_column: position.column,
        }
    }

    fn start(&self) -> TextPosition {
        self.position.min(self.anchor)
    }

    fn end(&self) -> TextPosition {
        self.position.max(self.anchor)
    }

    /// Первая и последняя строки курсора и его выделения. Если выделение кончается в начале строки,
    /// эту строку оно не захватывает.
    pub(super) fn lines(&self) -> (usize, usize) {
        let (start, end) = (self.start(), self.end());
        let is_last_excluded = end.line > start.line && end.column == 0;

        (start.line, end.line - usize::from(is_last_excluded))
    }

    /// Курсор, места которого перенесла `new_position`.
    pub(super) fn with_positions(
        &self,
        new_position: impl Fn(TextPosition) -> TextPosition,
    ) -> Self {
        Self {
            anchor: new_position(self.anchor),
            ..Self::at(new_position(self.position))
        }
    }
}

impl Editor {
    /// Курсоры в порядке добавления, главный - последним.
    pub fn carets(&self) -> impl Iterator<Item = CaretRange> + '_ {
        let main = self.main_caret();

        (self.other_carets.iter())
            .copied()
            .chain([main])
            .map(|caret| CaretRange {
                anchor: caret.anchor,
                position: caret.position,
            })
    }

    pub fn caret_count(&self) -> usize {
        self.other_carets.len() + 1
    }

    /// Есть ли выделение хотя бы у одного курсора.
    pub fn has_selection(&self) -> bool {
        self.carets().any(|caret| caret.has_selection())
    }

    /// Первая и последняя строка каждого курсора с его выделением, по порядку строк.
    pub(super) fn caret_blocks(&self) -> Vec<(usize, usize)> {
        let lines = |caret: CaretRange| (caret.position.line, caret.anchor.line);
        let mut blocks: Vec<(usize, usize)> = (self.carets().map(lines))
            .map(|(position, anchor)| (position.min(anchor), position.max(anchor)))
            .collect();
        blocks.sort_unstable();

        blocks
    }

    /// Идёт ли хоть одно выделение через несколько строк.
    pub(super) fn selects_several_lines(&self) -> bool {
        self.carets()
            .any(|caret| caret.position.line != caret.anchor.line)
    }

    pub(super) fn main_caret(&self) -> Caret {
        Caret {
            position: self.caret_position,
            anchor: self.anchor,
            goal_column: self.goal_column,
        }
    }

    fn set_main_caret(&mut self, caret: Caret) {
        (self.caret_position, self.anchor, self.goal_column) =
            (caret.position, caret.anchor, caret.goal_column);
    }

    pub(super) fn all_carets(&self) -> Vec<Caret> {
        let mut carets = self.other_carets.clone();
        carets.push(self.main_caret());

        carets
    }

    /// Ставит курсоры `carets` в порядке добавления; главный - последний. Пересекающиеся и стоящие
    /// в одном месте сливаются в добавленный позже.
    pub(super) fn set_carets(&mut self, carets: Vec<Caret>) {
        let mut sorted_carets: Vec<(usize, Caret)> = carets.into_iter().enumerate().collect();
        sorted_carets.sort_by_key(|(_, caret)| caret.start());
        let mut merged_carets: Vec<(usize, Caret)> = Vec::with_capacity(sorted_carets.len());
        for (order, caret) in sorted_carets {
            let Some((last_order, last)) = merged_carets.last_mut() else {
                merged_carets.push((order, caret));
                continue;
            };
            let has_empty = last.start() == last.end() || caret.start() == caret.end();
            let is_touching = caret.start() < last.end()
                || caret.start() == last.start()
                || (caret.start() == last.end() && has_empty);
            if !is_touching {
                merged_carets.push((order, caret));
                continue;
            }
            let (start, end) = (last.start(), last.end().max(caret.end()));
            let newer = if order > *last_order { caret } else { *last };
            let (anchor, position) = match newer.position >= newer.anchor {
                true => (start, end),
                false => (end, start),
            };
            *last = Caret {
                position,
                anchor,
                goal_column: newer.goal_column,
            };
            *last_order = (*last_order).max(order);
        }
        merged_carets.sort_by_key(|(order, _)| *order);
        let mut carets: Vec<Caret> = merged_carets.into_iter().map(|(_, caret)| caret).collect();
        if let Some(main_caret) = carets.pop() {
            self.set_main_caret(main_caret);
        }
        self.other_carets = carets;
    }

    /// Применяет `apply` к каждому курсору как к главному, с конца текста к началу: так правка не
    /// сдвигает места курсоров, до которых очередь ещё не дошла, а места уже пройденных
    /// пересчитываются по ней. `apply` получает номер курсора по порядку в тексте. Правки всех
    /// курсоров становятся одной записью отмены, и её отмена возвращает прежние курсоры.
    /// Возвращает, изменилось ли что-то.
    pub(super) fn for_each_caret(
        &mut self,
        mut apply: impl FnMut(&mut Self, usize) -> bool,
    ) -> bool {
        if self.other_carets.is_empty() {
            return apply(self, 0);
        }
        let carets = self.all_carets();
        let mut order: Vec<usize> = (0..carets.len()).collect();
        order.sort_by_key(|&index| std::cmp::Reverse(carets[index].start()));
        let undo_len_before = self.undo.len();
        // Буквы разных курсоров не дописываются в одну правку: набранное подряд склеивает
        // `merge_with_previous`.
        self.is_typing = false;
        let mut is_changed = false;
        // Уже пройденные курсоры: номер в `carets`, номера символов курсора и якоря без сдвига
        // `offset`, колонка. Они идут от конца текста к началу, поэтому правка левее последнего из
        // них сдвигает всех одинаково, и её сдвиг копится в `offset`. По одному они
        // пересчитываются, только если правка задела пройденное.
        let mut processed: Vec<(usize, isize, isize, usize)> = Vec::with_capacity(carets.len());
        let mut offset = 0isize;
        for (step, &index) in order.iter().enumerate() {
            self.set_main_caret(carets[index]);
            let edits_before = self.undo.len();
            is_changed |= apply(self, carets.len() - 1 - step);
            for edit in &self.undo[edits_before..] {
                let removed_length = edit.removed_text.chars().count() as isize;
                let inserted_length = edit.inserted_text.chars().count() as isize;
                let edit_start = edit.start as isize;
                let lowest =
                    (processed.last()).map(|&(_, caret, anchor, _)| caret.min(anchor) + offset);
                if lowest.is_none_or(|lowest| lowest >= edit_start + removed_length) {
                    offset += inserted_length - removed_length;
                    continue;
                }
                let shift_index = |char_index: &mut isize| {
                    *char_index = match *char_index + offset {
                        shifted if shifted >= edit_start + removed_length => {
                            shifted - removed_length + inserted_length
                        }
                        shifted if shifted > edit_start => edit_start + inserted_length,
                        shifted => shifted,
                    }
                };
                for (_, caret, anchor, _) in &mut processed {
                    shift_index(caret);
                    shift_index(anchor);
                }
                offset = 0;
            }
            let index_without_offset = |caret| self.buffer.index(caret) as isize - offset;
            processed.push((
                index,
                index_without_offset(self.caret_position),
                index_without_offset(self.anchor),
                self.goal_column,
            ));
        }
        let has_edits = self.undo.len() > undo_len_before;
        let mut new_carets = carets.clone();
        for (index, caret, anchor, goal) in processed {
            let position = self.buffer.position((caret + offset) as usize);
            new_carets[index] = Caret {
                position,
                anchor: self.buffer.position((anchor + offset) as usize),
                goal_column: if has_edits { position.column } else { goal },
            };
        }
        self.join_edits(undo_len_before, &carets);
        self.set_carets(new_carets);

        is_changed
    }

    /// Делает правки с записи `first` стопки отмены одним шагом; его отмена возвращает курсоры
    /// `old_carets`.
    pub(super) fn join_edits(&mut self, first: usize, old_carets: &[Caret]) {
        if let (Some((first_edit, other_edits)), Some((main_caret, other_carets))) = (
            self.undo[first..].split_first_mut(),
            old_carets.split_last(),
        ) {
            let first_edit = Arc::make_mut(first_edit);
            (first_edit.position, first_edit.anchor) = (main_caret.position, main_caret.anchor);
            first_edit.other_carets = other_carets.to_vec();
            other_edits
                .iter_mut()
                .for_each(|edit| Arc::make_mut(edit).undone_with_previous = true);
        }
    }

    /// Склеивает набранное подряд, чтобы оно отменялось одним шагом. Правки последней команды,
    /// сделанные с записи `first` стопки отмены, дописываются в правки прошлой, если их сделали те
    /// же курсоры и каждый продолжает свою.
    pub(super) fn merge_with_previous(&mut self, first: usize) {
        let count = self.undo.len() - first;
        let Some(previous_start) = first.checked_sub(count).filter(|_| count > 1) else {
            return;
        };
        let (previous_edits, new_edits) = self.undo[previous_start..].split_at_mut(count);
        let is_one_step = !previous_edits[0].undone_with_previous
            && previous_edits[1..]
                .iter()
                .all(|edit| edit.undone_with_previous);
        // Конец каждой прошлой правки сдвинут правками левее неё, сделанными после неё.
        let mut offset = 0isize;
        let mut continues_previous = true;
        for (previous, edit) in previous_edits.iter().zip(new_edits.iter()).rev() {
            let end = (previous.start + previous.inserted_text.chars().count()) as isize + offset;
            continues_previous &= edit.removed_text.is_empty() && edit.start as isize == end;
            offset += previous.inserted_text.chars().count() as isize
                - previous.removed_text.chars().count() as isize;
        }
        if !is_one_step || !continues_previous {
            return;
        }
        for (previous, edit) in previous_edits.iter_mut().zip(new_edits.iter()) {
            let previous = Arc::make_mut(previous);
            previous.inserted_text.push_str(&edit.inserted_text);
            previous.id = edit.id;
        }
        self.undo.truncate(first);
    }

    /// Делит `text` между курсорами по порядку в тексте. Если строк столько же, сколько курсоров,
    /// каждому достаётся своя, иначе возвращается `None`: каждый получает весь текст.
    pub(super) fn split_for_carets<'a>(&self, text: &'a str) -> Option<Vec<&'a str>> {
        // Строки делятся, как в буфере: переводом бывает и одиночный `\r`.
        let mut lines: Vec<&str> = (text.split_inclusive('\n'))
            .flat_map(|line| {
                let line = line.strip_suffix('\n').unwrap_or(line);

                line.strip_suffix('\r').unwrap_or(line).split('\r')
            })
            .collect();
        if text.ends_with('\r') && !text.ends_with("\r\r") && lines.last() == Some(&"") {
            lines.pop();
        }

        (!self.other_carets.is_empty() && lines.len() == self.caret_count()).then_some(lines)
    }

    /// Оставляет на каждой строке один курсор - добавленный последним.
    pub(super) fn keep_one_caret_per_line(&mut self) {
        let mut lines = HashSet::new();
        let mut carets: Vec<Caret> = (self.all_carets().into_iter().rev())
            .filter(|caret| lines.insert(caret.position.line))
            .collect();
        carets.reverse();
        self.set_carets(carets);
    }

    /// Из курсоров, чьи строки с выделением пересекаются, оставляет добавленный последним.
    pub(super) fn keep_one_caret_per_block(&mut self) {
        let mut blocks: Vec<(usize, usize)> = Vec::new();
        let mut carets: Vec<Caret> = (self.all_carets().into_iter().rev())
            .filter(|caret| {
                let (first, last) = caret.lines();
                let is_separate = (blocks.iter()).all(|block| last < block.0 || first > block.1);
                if is_separate {
                    blocks.push((first, last));
                }

                is_separate
            })
            .collect();
        carets.reverse();
        self.set_carets(carets);
    }

    /// Alt+щелчок. Убирает курсор в месте `position`, если он там есть и не единственный, иначе
    /// добавляет там новый главный.
    pub(super) fn toggle_caret(&mut self, position: TextPosition) -> bool {
        let mut carets = self.all_carets();
        match carets.iter().position(|caret| caret.position == position) {
            Some(_) if carets.len() == 1 => return false,
            Some(index) => {
                carets.remove(index);
            }
            None => carets.push(Caret::at(position)),
        }
        self.set_carets(carets);

        true
    }

    /// Добавляет главный курсор на строку выше (`step` = -1) или ниже (1) прежнего, в его колонке.
    pub(super) fn add_caret_line(&mut self, step: isize) -> bool {
        let position = self.motion_target(Motion::Lines(step), false);
        if self.row_at(position) == self.row_at(self.caret_position) {
            return false;
        }
        let mut carets = self.all_carets();
        carets.push(Caret {
            goal_column: self.goal_column,
            ..Caret::at(position)
        });
        let count = carets.len();
        self.set_carets(carets);

        self.caret_count() == count
    }

    /// Убирает главный курсор: главным становится добавленный перед ним.
    pub(super) fn drop_main_caret(&mut self) -> bool {
        let Some(previous) = self.other_carets.pop() else {
            return false;
        };
        self.set_main_caret(previous);

        true
    }

    /// Оставляет только главный курсор.
    pub(super) fn keep_main_caret(&mut self) -> bool {
        let had_others = !self.other_carets.is_empty();
        self.other_carets.clear();

        had_others
    }

    /// Ставит курсоры `ranges`, главный - последний.
    pub(super) fn place_carets(&mut self, ranges: Vec<CaretRange>) -> bool {
        let old_carets = self.all_carets();
        let carets: Vec<Caret> = (ranges.into_iter())
            .map(|CaretRange { anchor, position }| {
                let position = self.clamp(position);
                Caret {
                    anchor: self.clamp(anchor),
                    ..Caret::at(position)
                }
            })
            .collect();
        if carets.is_empty() {
            return false;
        }
        self.set_carets(carets);

        self.all_carets() != old_carets
    }

    /// Alt+J. Без выделения у главного курсора выделяет слово под ним. Иначе добавляет курсор с
    /// выделением на следующее вхождение выделенного, которое ещё не выделено; после последнего
    /// вхождения поиск продолжается с начала текста. Возвращает, изменилось ли что-то.
    pub(super) fn select_next(&mut self) -> bool {
        let Some(((start, end), matches)) = self.occurrences() else {
            return false;
        };
        if self.caret_position == self.anchor {
            return self.select(start, end);
        }
        let selected_starts: std::collections::BTreeSet<TextPosition> =
            self.all_carets().iter().map(Caret::start).collect();
        let next_index = matches.partition_point(|&(match_start, _)| match_start < end);
        let next_match = (matches[next_index..].iter().chain(&matches[..next_index]))
            .find(|(match_start, _)| !selected_starts.contains(match_start));
        let Some(&(anchor, position)) = next_match else {
            return false;
        };
        let mut carets = self.all_carets();
        carets.push(Caret {
            anchor,
            ..Caret::at(position)
        });
        self.set_carets(carets);

        true
    }

    /// Ctrl+Alt+Shift+J. Ставит курсоры с выделением на все вхождения выделенного у главного
    /// курсора, а без выделения - слова под ним. Главный остаётся на своём вхождении.
    pub(super) fn select_every(&mut self) -> bool {
        let Some(((start, _), mut matches)) = self.occurrences() else {
            return false;
        };

        if let Some(index) = matches
            .iter()
            .position(|&(match_start, _)| match_start == start)
        {
            let main_match = matches.remove(index);
            matches.push(main_match);
        }

        let ranges = matches
            .into_iter()
            .map(|(anchor, position)| CaretRange { anchor, position });

        self.place_carets(ranges.collect())
    }

    /// Что ищет Alt+J: выделение главного курсора, а без него - слово под ним. Возвращает его
    /// начало, конец и все вхождения по порядку. Если это целое слово, внутри других слов оно не
    /// ищется.
    fn occurrences(&self) -> Option<(TextRange, Vec<TextRange>)> {
        let (start, end) = match self.selection() {
            Some(range) => range,
            None => self.word_at(self.caret_position)?,
        };
        let rope = &self.buffer.text;
        let (start_index, end_index) = (self.buffer.index(start), self.buffer.index(end));
        let searched_text = rope.slice(start_index..end_index).to_string();
        let char_at = |index: usize| (index < rope.len_chars()).then(|| rope.char(index));
        let is_bounded = |from: usize, to: usize| {
            let previous_char = from.checked_sub(1).and_then(char_at);
            !previous_char.is_some_and(is_word) && !char_at(to).is_some_and(is_word)
        };
        let is_whole_word =
            searched_text.chars().all(is_word) && is_bounded(start_index, end_index);
        let text = rope.to_string();
        let matches = (text.match_indices(&searched_text))
            .map(|(byte, _)| rope.byte_to_char(byte))
            .map(|match_start| (match_start, match_start + (end_index - start_index)))
            .filter(|&(match_start, match_end)| {
                !is_whole_word || is_bounded(match_start, match_end)
            })
            .map(|(match_start, match_end)| {
                (
                    self.buffer.position(match_start),
                    self.buffer.position(match_end),
                )
            })
            .collect();

        Some(((start, end), matches))
    }

    /// Слово, внутри или у края которого стоит `position`. `None` - рядом нет слова.
    fn word_at(&self, position: TextPosition) -> Option<(TextPosition, TextPosition)> {
        let content = self.buffer.content(position.line);
        let len_after = content
            .chars_at(position.column)
            .take_while(|&ch| is_word(ch))
            .count();
        let len_before = (content.chars_at(position.column).reversed())
            .take_while(|&ch| is_word(ch))
            .count();
        let (line, column) = (position.line, position.column);

        (len_before + len_after > 0).then(|| {
            (
                TextPosition {
                    line,
                    column: column - len_before,
                },
                TextPosition {
                    line,
                    column: column + len_after,
                },
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::Command;
    use super::super::tests::{place, text};
    use super::*;
    use crate::buffer::tests::buffer;

    fn position(line: usize, column: usize) -> TextPosition {
        TextPosition { line, column }
    }

    fn range(anchor: TextPosition, position: TextPosition) -> CaretRange {
        CaretRange { anchor, position }
    }

    fn carets(editor: &Editor) -> Vec<(usize, usize)> {
        let mut positions: Vec<_> = (editor.carets())
            .map(|caret| (caret.position.line, caret.position.column))
            .collect();
        positions.sort();

        positions
    }

    fn type_text(editor: &mut Editor, text: &str) {
        for ch in text.chars() {
            editor.apply(Command::Type(ch.into()));
        }
    }

    #[test]
    fn edits_go_to_every_caret_on_one_line_and_on_different_lines() {
        let mut editor = Editor::new(buffer("carets-edit", "ab\ncd\nef"));
        editor.apply(Command::ToggleCaret(position(0, 1)));
        editor.apply(Command::ToggleCaret(position(0, 2)));
        editor.apply(Command::ToggleCaret(position(2, 0)));
        assert_eq!(editor.caret_count(), 4);
        type_text(&mut editor, "x");
        assert_eq!(text(&editor), "xaxbx\ncd\nxef");
        assert_eq!(carets(&editor), [(0, 1), (0, 3), (0, 5), (2, 1)]);
        editor.apply(Command::NewLine);
        assert_eq!(text(&editor), "x\nax\nbx\n\ncd\nx\nef");
        assert_eq!(
            editor.caret_position(),
            position(6, 0),
            "главный - последний добавленный"
        );
        editor.apply(Command::Delete(Motion::Left));
        assert_eq!(text(&editor), "xaxbx\ncd\nxef");
        // Отмена убирает перевод строки сразу у всех курсоров.
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "x\nax\nbx\n\ncd\nx\nef");
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "xaxbx\ncd\nxef");
        assert_eq!(carets(&editor), [(0, 1), (0, 3), (0, 5), (2, 1)]);
    }

    #[test]
    fn typed_run_and_its_carets_come_back_in_one_undo_step() {
        let mut editor = Editor::new(buffer("carets-undo", "раз\nдва\nтри"));
        place(&mut editor, 0, 3, false);
        editor.apply(Command::AddCaretLine(1));
        editor.apply(Command::AddCaretLine(1));
        type_text(&mut editor, "ок!");
        assert_eq!(text(&editor), "разок!\nдваок!\nтриок!");
        editor.apply(Command::SingleCaret);
        assert!(editor.apply(Command::Undo));
        assert_eq!(text(&editor), "раз\nдва\nтри");
        assert_eq!(carets(&editor), [(0, 3), (1, 3), (2, 3)]);
        assert_eq!(editor.caret_position(), position(2, 3));
        assert!(!editor.apply(Command::Undo));
        editor.apply(Command::Redo);
        assert_eq!(text(&editor), "разок!\nдваок!\nтриок!");
        assert_eq!(editor.caret_count(), 1);
    }

    #[test]
    fn carets_that_meet_merge_into_one() {
        let mut editor = Editor::new(buffer("carets-merge", "abc\nd"));
        editor.apply(Command::ToggleCaret(position(0, 1)));
        editor.apply(Command::ToggleCaret(position(0, 2)));
        assert_eq!(editor.caret_count(), 3);
        editor.apply(Command::Move {
            motion: Motion::LineStart,
            select: false,
        });
        assert_eq!(carets(&editor), [(0, 0)]);
        // Выделения, налезшие друг на друга, - одно выделение.
        editor.apply(Command::ToggleCaret(position(1, 1)));
        editor.apply(Command::Move {
            motion: Motion::Right,
            select: true,
        });
        editor.apply(Command::Move {
            motion: Motion::Right,
            select: true,
        });
        assert_eq!(editor.caret_count(), 2);
        for _ in 0..3 {
            editor.apply(Command::Move {
                motion: Motion::Right,
                select: true,
            });
        }
        assert_eq!(editor.caret_count(), 1);
        assert_eq!(editor.selection(), Some((position(0, 0), position(1, 1))));
        // Щелчок с Alt по единственному курсору его не убирает, а по одному из нескольких -
        // убирает.
        assert!(!editor.apply(Command::ToggleCaret(position(1, 1))));
        editor.apply(Command::ToggleCaret(position(0, 3)));
        assert!(editor.apply(Command::ToggleCaret(position(0, 3))));
        assert_eq!(editor.caret_count(), 1);
    }

    #[test]
    fn pasted_lines_go_one_per_caret_and_copied_selections_join_by_lines() {
        let mut editor = Editor::new(buffer("carets-paste", "a = 1;\nb = 2;\r\nc"));
        editor.apply(Command::SelectWord(position(0, 0)));
        editor.apply(Command::SetCarets(vec![
            range(position(0, 0), position(0, 1)),
            range(position(1, 0), position(1, 1)),
        ]));
        assert_eq!(editor.selected_text().as_deref(), Some("a\nb"));
        editor.apply(Command::Insert("x\r\ny".into()));
        assert_eq!(text(&editor), "x = 1;\ny = 2;\r\nc");
        editor.apply(Command::Insert("1\r2".into()));
        assert_eq!(text(&editor), "x1 = 1;\ny2 = 2;\r\nc");
        editor.apply(Command::Undo);
        editor.apply(Command::Insert("1\n2\n3".into()));
        assert_eq!(text(&editor), "x1\n2\n3 = 1;\ny1\n2\n3 = 2;\r\nc");
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "x = 1;\ny = 2;\r\nc");
        assert_eq!(editor.caret_count(), 2);
    }

    #[test]
    fn whole_lines_are_cut_and_pasted_one_per_caret() {
        let mut editor = Editor::new(buffer("carets-lines", "1\n2\n3\n4"));
        editor.apply(Command::SetCarets(vec![
            range(position(0, 0), position(0, 0)),
            range(position(0, 1), position(0, 1)),
            range(position(2, 1), position(2, 1)),
        ]));
        assert_eq!(editor.line_text(), "1\n3\n");
        editor.apply(Command::CutLine);
        assert_eq!(text(&editor), "2\n4");
        assert_eq!(carets(&editor), [(0, 1), (1, 1)]);
        editor.apply(Command::InsertLine("1\n3\n".into()));
        assert_eq!(text(&editor), "1\n2\n3\n4");
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "2\n4");
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "1\n2\n3\n4");
    }

    #[test]
    fn alt_j_selects_the_word_then_next_occurrences_and_backs_off() {
        let mut editor = Editor::new(buffer("carets-next", "foo bar\nfoobar foo\nfoo"));
        place(&mut editor, 1, 9, false);
        assert!(editor.apply(Command::SelectNext));
        assert_eq!(editor.selection(), Some((position(1, 7), position(1, 10))));
        // Целое слово ищется только целым словом; после последнего вхождения поиск идёт с начала.
        editor.apply(Command::SelectNext);
        assert_eq!(editor.selection(), Some((position(2, 0), position(2, 3))));
        editor.apply(Command::SelectNext);
        assert_eq!(editor.selection(), Some((position(0, 0), position(0, 3))));
        assert!(!editor.apply(Command::SelectNext));
        assert_eq!(editor.caret_count(), 3);
        assert!(editor.apply(Command::DropLast));
        assert_eq!(editor.selection(), Some((position(2, 0), position(2, 3))));
        type_text(&mut editor, "z");
        assert_eq!(text(&editor), "foo bar\nfoobar z\nz");
        assert!(editor.apply(Command::SingleCaret));
        assert!(!editor.apply(Command::SingleCaret));
        assert_eq!(editor.caret_position(), position(2, 1));
        // Часть слова ищется и внутри слов. Все вхождения выделяются разом.
        editor.apply(Command::SetCarets(vec![range(
            position(0, 0),
            position(0, 2),
        )]));
        assert!(editor.apply(Command::SelectEvery));
        assert_eq!(carets(&editor), [(0, 2), (1, 2)]);
        assert_eq!(editor.caret_position(), position(0, 2));
        // Без слова под курсором искать нечего.
        place(&mut editor, 0, 3, false);
        editor.apply(Command::Type(" ".into()));
        place(&mut editor, 0, 4, false);
        assert!(!editor.apply(Command::SelectNext));
    }

    #[test]
    fn caret_lines_stop_at_the_file_edges() {
        let mut editor = Editor::new(buffer("carets-lines-edge", "длинная\nк\nдлинная"));
        place(&mut editor, 0, 5, false);
        editor.apply(Command::AddCaretLine(1));
        editor.apply(Command::AddCaretLine(1));
        assert!(!editor.apply(Command::AddCaretLine(1)));
        assert_eq!(carets(&editor), [(0, 5), (1, 1), (2, 5)]);
        editor.apply(Command::Move {
            motion: Motion::Lines(-1),
            select: false,
        });
        assert_eq!(carets(&editor), [(0, 5), (1, 1)]);
    }
}
