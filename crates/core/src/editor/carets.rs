//! Несколько курсоров: набор и слияние пересекающихся, команда каждому курсору одной записью
//! отмены, курсоры по строкам и на вхождения выделенного.

use std::collections::HashSet;

use super::{Editor, Motion};
use crate::{buffer::TextPosition, word::is_word};

/// Курсор и второй край его выделения; без выделения они совпадают.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaretRange {
    pub anchor: TextPosition,
    pub position: TextPosition,
}

impl CaretRange {
    /// Есть ли выделение.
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

/// Курсор: место, второй край выделения и колонка, к которой он стремится по строкам.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Caret {
    pub(super) position: TextPosition,
    pub(super) anchor: TextPosition,
    pub(super) goal: usize,
}

impl Caret {
    fn at(position: TextPosition) -> Self {
        Self {
            position,
            anchor: position,
            goal: position.column,
        }
    }

    fn start(&self) -> TextPosition {
        self.position.min(self.anchor)
    }

    fn end(&self) -> TextPosition {
        self.position.max(self.anchor)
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

    /// Первая и последняя строка, на которых стоят курсоры и края их выделений.
    pub(super) fn span(&self) -> (usize, usize) {
        let lines = self
            .carets()
            .flat_map(|caret| [caret.position.line, caret.anchor.line]);

        lines.fold((usize::MAX, 0), |(low, high), line| {
            (low.min(line), high.max(line))
        })
    }

    fn main_caret(&self) -> Caret {
        Caret {
            position: self.caret_position,
            anchor: self.anchor,
            goal: self.goal_column,
        }
    }

    fn set_main_caret(&mut self, caret: Caret) {
        (self.caret_position, self.anchor, self.goal_column) =
            (caret.position, caret.anchor, caret.goal);
    }

    pub(super) fn all(&self) -> Vec<Caret> {
        let mut all = self.other_carets.clone();
        all.push(self.main_caret());

        all
    }

    /// Ставит курсоры `carets` в порядке добавления, главный - последний; пересекающиеся
    /// и стоящие в одном месте сливаются в новейший из них.
    pub(super) fn set_carets(&mut self, carets: Vec<Caret>) {
        let mut sorted: Vec<(usize, Caret)> = carets.into_iter().enumerate().collect();
        sorted.sort_by_key(|(_, caret)| caret.start());
        let mut merged: Vec<(usize, Caret)> = Vec::with_capacity(sorted.len());
        for (order, caret) in sorted {
            let Some((last_order, last)) = merged.last_mut() else {
                merged.push((order, caret));
                continue;
            };
            let empty = last.start() == last.end() || caret.start() == caret.end();
            let meets = caret.start() < last.end()
                || caret.start() == last.start()
                || (caret.start() == last.end() && empty);
            if !meets {
                merged.push((order, caret));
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
                goal: newer.goal,
            };
            *last_order = (*last_order).max(order);
        }
        merged.sort_by_key(|(order, _)| *order);
        let mut carets: Vec<Caret> = merged.into_iter().map(|(_, caret)| caret).collect();
        if let Some(main) = carets.pop() {
            self.set_main_caret(main);
        }
        self.other_carets = carets;
    }

    /// Применяет `apply` к каждому курсору как к главному, с конца текста к началу: правка не
    /// сдвигает места курсоров, до которых очередь ещё не дошла, а уже пройденные сдвигаются
    /// по ней. `apply` получает номер курсора по порядку в тексте. Правки всех курсоров -
    /// одна запись отмены, её отмена возвращает и набор курсоров. Возвращает, изменилось ли
    /// что-то.
    pub(super) fn for_each_caret(
        &mut self,
        mut apply: impl FnMut(&mut Self, usize) -> bool,
    ) -> bool {
        if self.other_carets.is_empty() {
            return apply(self, 0);
        }
        let carets = self.all();
        let mut order: Vec<usize> = (0..carets.len()).collect();
        order.sort_by_key(|&index| std::cmp::Reverse(carets[index].start()));
        let first = self.undo.len();
        // Буквы разных курсоров не дописываются в одну правку: склейку набора делает `join`.
        self.typing = false;
        let mut changed = false;
        // Пройденные курсоры: номер в наборе, курсор и якорь номерами символов без сдвига
        // `offset`, колонка. Они идут от конца текста к началу, так что правка левее последнего
        // сдвигает всех на одно и то же - это копится в `offset`, по одному они сдвигаются,
        // только если правка задела пройденное.
        let mut done: Vec<(usize, isize, isize, usize)> = Vec::with_capacity(carets.len());
        let mut offset = 0isize;
        for (step, &index) in order.iter().enumerate() {
            self.set_main_caret(carets[index]);
            let edits = self.undo.len();
            changed |= apply(self, carets.len() - 1 - step);
            for edit in &self.undo[edits..] {
                let removed = edit.removed.chars().count() as isize;
                let inserted = edit.inserted.chars().count() as isize;
                let at = edit.at as isize;
                let lowest = (done.last()).map(|&(_, caret, anchor, _)| caret.min(anchor) + offset);
                if lowest.is_none_or(|lowest| lowest >= at + removed) {
                    offset += inserted - removed;
                    continue;
                }
                let shift = |place: &mut isize| {
                    *place = match *place + offset {
                        moved if moved >= at + removed => moved - removed + inserted,
                        moved if moved > at => at + inserted,
                        moved => moved,
                    }
                };
                for (_, caret, anchor, _) in &mut done {
                    shift(caret);
                    shift(anchor);
                }
                offset = 0;
            }
            let place = |caret| self.buffer.index(caret) as isize - offset;
            done.push((
                index,
                place(self.caret_position),
                place(self.anchor),
                self.goal_column,
            ));
        }
        let edited = self.undo.len() > first;
        let mut placed = carets.clone();
        for (index, caret, anchor, goal) in done {
            let position = self.buffer.position((caret + offset) as usize);
            placed[index] = Caret {
                position,
                anchor: self.buffer.position((anchor + offset) as usize),
                goal: if edited { position.column } else { goal },
            };
        }
        if let Some((head, rest)) = self.undo[first..].split_first_mut() {
            let main = carets[carets.len() - 1];
            (head.position, head.anchor) = (main.position, main.anchor);
            head.others = carets[..carets.len() - 1].to_vec();
            rest.iter_mut()
                .for_each(|edit| edit.undone_with_previous = true);
        }
        self.set_carets(placed);

        changed
    }

    /// Набор продолжается: правки последней команды, сделанные с `first`-й записи стопки
    /// отмены, дописываются в правки прошлой, если та набрана теми же курсорами и каждый
    /// продолжает свою. Отмена снимает набранное подряд одним шагом.
    pub(super) fn merge_with_previous(&mut self, first: usize) {
        let count = self.undo.len() - first;
        let Some(start) = first.checked_sub(count).filter(|_| count > 1) else {
            return;
        };
        let (old, new) = self.undo[start..].split_at_mut(count);
        let grouped =
            !old[0].undone_with_previous && old[1..].iter().all(|edit| edit.undone_with_previous);
        // Конец каждой прошлой правки сдвинут правками левее неё, сделанными после неё.
        let mut left = 0isize;
        let mut follows = true;
        for (old, new) in old.iter().zip(new.iter()).rev() {
            let end = (old.at + old.inserted.chars().count()) as isize + left;
            follows &= new.removed.is_empty() && new.at as isize == end;
            left += old.inserted.chars().count() as isize - old.removed.chars().count() as isize;
        }
        if !grouped || !follows {
            return;
        }
        for (old, new) in old.iter_mut().zip(new.iter()) {
            old.inserted.push_str(&new.inserted);
            old.id = new.id;
        }
        self.undo.truncate(first);
    }

    /// Тексты для курсоров по порядку в тексте: строки `text`, если их столько же, сколько
    /// курсоров, иначе `None` - каждому весь текст.
    pub(super) fn split_for_carets<'a>(&self, text: &'a str) -> Option<Vec<&'a str>> {
        let lines: Vec<&str> = text.lines().collect();

        (!self.other_carets.is_empty() && lines.len() == self.caret_count()).then_some(lines)
    }

    /// Оставляет по одному курсору на строке: новейший.
    pub(super) fn one_per_line(&mut self) {
        let mut lines = HashSet::new();
        let mut carets: Vec<Caret> = (self.all().into_iter().rev())
            .filter(|caret| lines.insert(caret.position.line))
            .collect();
        carets.reverse();
        self.set_carets(carets);
    }

    /// Alt+щелчок: курсор в месте `at` убирается, если он там есть и не единственный, иначе
    /// добавляется главным.
    pub(super) fn toggle_caret(&mut self, at: TextPosition) -> bool {
        let mut carets = self.all();
        match carets.iter().position(|caret| caret.position == at) {
            Some(_) if carets.len() == 1 => return false,
            Some(index) => {
                carets.remove(index);
            }
            None => carets.push(Caret::at(at)),
        }
        self.set_carets(carets);

        true
    }

    /// Новый главный курсор на строку выше (`step` -1) или ниже (1) главного, в его колонке.
    pub(super) fn caret_line(&mut self, step: isize) -> bool {
        let position = self.target(Motion::Lines(step), false);
        if self.row_at(position) == self.row_at(self.caret_position) {
            return false;
        }
        let mut carets = self.all();
        carets.push(Caret {
            goal: self.goal_column,
            ..Caret::at(position)
        });
        let count = carets.len();
        self.set_carets(carets);

        self.caret_count() == count
    }

    /// Убирает главный курсор: главным становится добавленный перед ним.
    pub(super) fn drop_last(&mut self) -> bool {
        let Some(previous) = self.other_carets.pop() else {
            return false;
        };
        self.set_main_caret(previous);

        true
    }

    /// Оставляет только главный курсор.
    pub(super) fn keep_main_caret(&mut self) -> bool {
        let many = !self.other_carets.is_empty();
        self.other_carets.clear();

        many
    }

    /// Ставит курсоры `ranges`, главный - последний.
    pub(super) fn place_carets(&mut self, ranges: Vec<CaretRange>) -> bool {
        let before = self.all();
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

        self.all() != before
    }

    /// Alt+J: без выделения у главного курсора выделяет слово под ним, иначе добавляет курсор
    /// с выделением на следующее после главного вхождение выделенного (по кругу), ещё не
    /// выделенное. Возвращает, изменилось ли что-то.
    pub(super) fn select_next(&mut self) -> bool {
        let Some(((start, end), matches)) = self.occurrences() else {
            return false;
        };
        if self.caret_position == self.anchor {
            return self.select(start, end);
        }
        let taken: std::collections::BTreeSet<TextPosition> =
            self.all().iter().map(Caret::start).collect();
        let from = matches.partition_point(|&(at, _)| at < end);
        let next =
            (matches[from..].iter().chain(&matches[..from])).find(|(at, _)| !taken.contains(at));
        let Some(&(anchor, position)) = next else {
            return false;
        };
        let mut carets = self.all();
        carets.push(Caret {
            anchor,
            ..Caret::at(position)
        });
        self.set_carets(carets);

        true
    }

    /// Ctrl+Alt+Shift+J: курсоры с выделением на все вхождения выделенного у главного курсора
    /// (без выделения - слова под ним); главный - на своём вхождении.
    pub(super) fn select_every(&mut self) -> bool {
        let Some(((start, _), mut matches)) = self.occurrences() else {
            return false;
        };

        if let Some(own) = matches.iter().position(|&(at, _)| at == start) {
            let own = matches.remove(own);
            matches.push(own);
        }

        let ranges = matches
            .into_iter()
            .map(|(anchor, position)| CaretRange { anchor, position });

        self.place_carets(ranges.collect())
    }

    /// Искомое для Alt+J: выделение главного курсора, а без него - слово под ним; его начало,
    /// конец и все вхождения по порядку. Целое слово ищется только целым словом.
    fn occurrences(&self) -> Option<(TextRange, Vec<TextRange>)> {
        let (start, end) = match self.selection() {
            Some(range) => range,
            None => self.word_at(self.caret_position)?,
        };
        let rope = &self.buffer.text;
        let (from, to) = (self.buffer.index(start), self.buffer.index(end));
        let needle = rope.slice(from..to).to_string();
        let sign = |at: usize| (at < rope.len_chars()).then(|| rope.char(at));
        let bounded = |from: usize, to: usize| {
            let before = from.checked_sub(1).and_then(sign);
            !before.is_some_and(is_word) && !sign(to).is_some_and(is_word)
        };
        let whole = needle.chars().all(is_word) && bounded(from, to);
        let text = rope.to_string();
        let matches = (text.match_indices(&needle))
            .map(|(byte, _)| rope.byte_to_char(byte))
            .map(|at| (at, at + (to - from)))
            .filter(|&(at, end)| !whole || bounded(at, end))
            .map(|(at, end)| (self.buffer.position(at), self.buffer.position(end)))
            .collect();

        Some(((start, end), matches))
    }

    /// Слово, внутри или у края которого стоит курсор `at`. `None` - рядом нет слова.
    fn word_at(&self, at: TextPosition) -> Option<(TextPosition, TextPosition)> {
        let content = self.buffer.content(at.line);
        let right = content
            .chars_at(at.column)
            .take_while(|&sign| is_word(sign))
            .count();
        let left = (content.chars_at(at.column).reversed())
            .take_while(|&sign| is_word(sign))
            .count();
        let (line, column) = (at.line, at.column);

        (left + right > 0).then(|| {
            (
                TextPosition {
                    line,
                    column: column - left,
                },
                TextPosition {
                    line,
                    column: column + right,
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

    fn at(line: usize, column: usize) -> TextPosition {
        TextPosition { line, column }
    }

    fn range(anchor: TextPosition, position: TextPosition) -> CaretRange {
        CaretRange { anchor, position }
    }

    fn carets(editor: &Editor) -> Vec<(usize, usize)> {
        let mut all: Vec<_> = (editor.carets())
            .map(|caret| (caret.position.line, caret.position.column))
            .collect();
        all.sort();

        all
    }

    fn typed(editor: &mut Editor, text: &str) {
        for sign in text.chars() {
            editor.apply(Command::Type(sign.into()));
        }
    }

    #[test]
    fn edits_go_to_every_caret_on_one_line_and_on_different_lines() {
        let mut editor = Editor::new(buffer("carets-edit", "ab\ncd\nef"));
        editor.apply(Command::ToggleCaret(at(0, 1)));
        editor.apply(Command::ToggleCaret(at(0, 2)));
        editor.apply(Command::ToggleCaret(at(2, 0)));
        assert_eq!(editor.caret_count(), 4);
        typed(&mut editor, "x");
        assert_eq!(text(&editor), "xaxbx\ncd\nxef");
        assert_eq!(carets(&editor), [(0, 1), (0, 3), (0, 5), (2, 1)]);
        editor.apply(Command::NewLine);
        assert_eq!(text(&editor), "x\nax\nbx\n\ncd\nx\nef");
        assert_eq!(
            editor.caret_position(),
            at(6, 0),
            "главный - последний добавленный"
        );
        editor.apply(Command::Delete(Motion::Left));
        assert_eq!(text(&editor), "xaxbx\ncd\nxef");
        // Отмена снимает перевод строки сразу у всех курсоров.
        editor.apply(Command::Undo);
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
        typed(&mut editor, "ок!");
        assert_eq!(text(&editor), "разок!\nдваок!\nтриок!");
        editor.apply(Command::SingleCaret);
        assert!(editor.apply(Command::Undo));
        assert_eq!(text(&editor), "раз\nдва\nтри");
        assert_eq!(carets(&editor), [(0, 3), (1, 3), (2, 3)]);
        assert_eq!(editor.caret_position(), at(2, 3));
        assert!(!editor.apply(Command::Undo));
        editor.apply(Command::Redo);
        assert_eq!(text(&editor), "разок!\nдваок!\nтриок!");
        assert_eq!(editor.caret_count(), 1);
    }

    #[test]
    fn carets_that_meet_merge_into_one() {
        let mut editor = Editor::new(buffer("carets-merge", "abc\nd"));
        editor.apply(Command::ToggleCaret(at(0, 1)));
        editor.apply(Command::ToggleCaret(at(0, 2)));
        assert_eq!(editor.caret_count(), 3);
        editor.apply(Command::Move {
            motion: Motion::LineStart,
            select: false,
        });
        assert_eq!(carets(&editor), [(0, 0)]);
        // Выделения, налезшие друг на друга, - одно выделение.
        editor.apply(Command::ToggleCaret(at(1, 1)));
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
        assert_eq!(editor.selection(), Some((at(0, 0), at(1, 1))));
        // Щелчок с Alt по единственному курсору его не убирает, по другому - убирает.
        assert!(!editor.apply(Command::ToggleCaret(at(1, 1))));
        editor.apply(Command::ToggleCaret(at(0, 3)));
        assert!(editor.apply(Command::ToggleCaret(at(0, 3))));
        assert_eq!(editor.caret_count(), 1);
    }

    #[test]
    fn pasted_lines_go_one_per_caret_and_copied_selections_join_by_lines() {
        let mut editor = Editor::new(buffer("carets-paste", "a = 1;\nb = 2;\r\nc"));
        editor.apply(Command::SelectWord(at(0, 0)));
        editor.apply(Command::SetCarets(vec![
            range(at(0, 0), at(0, 1)),
            range(at(1, 0), at(1, 1)),
        ]));
        assert_eq!(editor.selected_text().as_deref(), Some("a\nb"));
        editor.apply(Command::Insert("x\r\ny".into()));
        assert_eq!(text(&editor), "x = 1;\ny = 2;\r\nc");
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
            range(at(0, 0), at(0, 0)),
            range(at(0, 1), at(0, 1)),
            range(at(2, 1), at(2, 1)),
        ]));
        assert_eq!(editor.line_text(), "1\n3\n");
        editor.apply(Command::CutLine);
        assert_eq!(text(&editor), "2\n4");
        assert_eq!(carets(&editor), [(0, 1), (1, 1)]);
        editor.apply(Command::InsertLine("1\n3\n".into()));
        assert_eq!(text(&editor), "1\n2\n3\n4");
        editor.apply(Command::Undo);
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "1\n2\n3\n4");
    }

    #[test]
    fn alt_j_selects_the_word_then_next_occurrences_and_backs_off() {
        let mut editor = Editor::new(buffer("carets-next", "foo bar\nfoobar foo\nfoo"));
        place(&mut editor, 1, 9, false);
        assert!(editor.apply(Command::SelectNext));
        assert_eq!(editor.selection(), Some((at(1, 7), at(1, 10))));
        // Целое слово ищется целым словом, по кругу.
        editor.apply(Command::SelectNext);
        assert_eq!(editor.selection(), Some((at(2, 0), at(2, 3))));
        editor.apply(Command::SelectNext);
        assert_eq!(editor.selection(), Some((at(0, 0), at(0, 3))));
        assert!(!editor.apply(Command::SelectNext));
        assert_eq!(editor.caret_count(), 3);
        assert!(editor.apply(Command::DropLast));
        assert_eq!(editor.selection(), Some((at(2, 0), at(2, 3))));
        typed(&mut editor, "z");
        assert_eq!(text(&editor), "foo bar\nfoobar z\nz");
        assert!(editor.apply(Command::SingleCaret));
        assert!(!editor.apply(Command::SingleCaret));
        assert_eq!(editor.caret_position(), at(2, 1));
        // Часть слова ищется и внутри слов; все вхождения - разом.
        editor.apply(Command::SetCarets(vec![range(at(0, 0), at(0, 2))]));
        assert!(editor.apply(Command::SelectEvery));
        assert_eq!(carets(&editor), [(0, 2), (1, 2)]);
        assert_eq!(editor.caret_position(), at(0, 2));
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
