//! Отмена и возврат правок, номер состояния текста и признак несохранённых правок.

use std::sync::{Arc, atomic::Ordering};

use ropey::Rope;

use super::{EDITS, Editor, carets::Caret};
use crate::buffer::TextPosition;

/// Наибольший объём текста в истории правок одного файла, байт. За день руками набираются сотни
/// килобайт; предела достигают только десятки замен или вставок по мегабайту и больше.
const MAX_HISTORY_SIZE: usize = 64 << 20;

/// Правка текста и то, что нужно для её отмены.
#[derive(Clone, Debug)]
pub(super) struct Edit {
    pub(super) id: u64,
    /// Номер первого затронутого символа.
    pub(super) start: usize,
    pub(super) removed_text: String,
    pub(super) inserted_text: String,
    /// Курсор и якорь до правки.
    pub(super) position: TextPosition,
    pub(super) anchor: TextPosition,
    /// Остальные курсоры до правки. Есть только у первой правки команды, которую сделали несколько
    /// курсоров.
    pub(super) other_carets: Vec<Caret>,
    /// Отменяется и возвращается вместе с предыдущей правкой в стопке.
    pub(super) undone_with_previous: bool,
}

impl Edit {
    fn size(&self) -> usize {
        self.removed_text.len() + self.inserted_text.len()
    }
}

/// Правки текста, которые можно отменить и вернуть: копия безымянного текста хранит их вместе с
/// ним.
#[derive(Clone, Debug, Default)]
pub struct EditHistory {
    undo: Vec<Arc<Edit>>,
    redo: Vec<Arc<Edit>>,
}

/// Номер правки свой у каждой, и правка с ним не меняется.
impl PartialEq for EditHistory {
    fn eq(&self, other: &Self) -> bool {
        let key = |edits: &[Arc<Edit>]| (edits.len(), edits.last().map(|edit| edit.id));

        (key(&self.undo), key(&self.redo)) == (key(&other.undo), key(&other.redo))
    }
}

/// Места курсора и якоря: `строка.колонка-строка.колонка`.
fn format_caret(position: TextPosition, anchor: TextPosition) -> String {
    format!(
        "{}.{}-{}.{}",
        position.line, position.column, anchor.line, anchor.column
    )
}

fn parse_caret(text: &str) -> Option<(TextPosition, TextPosition)> {
    let parse_position = |text: &str| {
        let (line, column) = text.split_once('.')?;

        Some(TextPosition {
            line: line.parse().ok()?,
            column: column.parse().ok()?,
        })
    };
    let (position, anchor) = text.split_once('-')?;

    Some((parse_position(position)?, parse_position(anchor)?))
}

impl Edit {
    /// Строка `<стопка> <начало> <с прошлой ли> <удалено байт> <вставлено байт> <курсоры>`, а за ней
    /// удалённый и вставленный текст.
    fn write_to(&self, stack: char, out: &mut String) {
        let undone_with_previous = u8::from(self.undone_with_previous);
        let (removed_length, inserted_length) = (self.removed_text.len(), self.inserted_text.len());
        let others = self.other_carets.iter().map(|it| (it.position, it.anchor));
        let carets: Vec<String> = [(self.position, self.anchor)]
            .into_iter()
            .chain(others)
            .map(|(position, anchor)| format_caret(position, anchor))
            .collect();
        let carets = carets.join(",");
        out.push_str(&format!(
            "{stack} {} {undone_with_previous} {removed_length} {inserted_length} {carets}\n",
            self.start
        ));
        out.push_str(&self.removed_text);
        out.push_str(&self.inserted_text);
        out.push('\n');
    }

    /// Читает правку из начала `text`; возвращает её стопку, её саму и остаток.
    fn read_from(text: &str) -> Option<(&str, Edit, &str)> {
        let (header, rest) = text.split_once('\n')?;
        let fields: Vec<&str> = header.split(' ').collect();
        let [
            stack,
            start,
            undone_with_previous,
            removed_length,
            inserted_length,
            carets,
        ] = fields[..]
        else {
            return None;
        };
        let (removed_text, rest) = rest.split_at_checked(removed_length.parse().ok()?)?;
        let (inserted_text, rest) = rest.split_at_checked(inserted_length.parse().ok()?)?;
        let mut carets = carets.split(',').map(parse_caret);
        let (position, anchor) = carets.next()??;
        let other_carets = carets.map(|caret| {
            let (position, anchor) = caret?;

            Some(Caret {
                position,
                anchor,
                goal_column: position.column,
            })
        });
        let edit = Edit {
            id: EDITS.fetch_add(1, Ordering::Relaxed) + 1,
            start: start.parse().ok()?,
            removed_text: removed_text.to_owned(),
            inserted_text: inserted_text.to_owned(),
            position,
            anchor,
            other_carets: other_carets.collect::<Option<_>>()?,
            undone_with_previous: undone_with_previous == "1",
        };

        Some((stack, edit, rest.strip_prefix('\n')?))
    }
}

/// Заменяет в `text` текст `old` с символа `start` на `new`; `None` - там лежит не он.
fn swap(text: &mut Rope, start: usize, old: &str, new: &str) -> Option<()> {
    let end = start.checked_add(old.chars().count())?;
    if text.get_slice(start..end)? != old {
        return None;
    }
    text.remove(start..end);
    text.insert(start, new);

    Some(())
}

impl EditHistory {
    /// Запись истории для файла копии; читает её `parse`.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for (stack, edits) in [('u', &self.undo), ('r', &self.redo)] {
            for edit in edits {
                edit.write_to(stack, &mut out);
            }
        }

        out
    }

    /// Читает запись `record`. `None` - она испорчена или относится не к тексту `text`: такую
    /// историю отменять нельзя.
    pub fn parse(record: &str, text: &str) -> Option<EditHistory> {
        let (mut history, mut rest) = (EditHistory::default(), record);
        while !rest.is_empty() {
            let (stack, edit, next) = Edit::read_from(rest)?;
            match stack {
                "u" => history.undo.push(Arc::new(edit)),
                "r" => history.redo.push(Arc::new(edit)),
                _ => return None,
            }
            rest = next;
        }
        let is_inside = |text: &Rope, edit: &Edit| {
            let others = edit.other_carets.iter().map(|it| (it.position, it.anchor));
            let mut positions = [(edit.position, edit.anchor)]
                .into_iter()
                .chain(others)
                .flat_map(|(position, anchor)| [position, anchor]);

            positions.all(|position| {
                (text.get_line(position.line))
                    .is_some_and(|line| position.column <= line.len_chars())
            })
        };
        let current = Rope::from_str(text);
        let mut undone_text = current.clone();
        for edit in history.undo.iter().rev() {
            swap(
                &mut undone_text,
                edit.start,
                &edit.inserted_text,
                &edit.removed_text,
            )?;
            is_inside(&undone_text, edit).then_some(())?;
        }
        let mut redone_text = current;
        for edit in history.redo.iter().rev() {
            is_inside(&redone_text, edit).then_some(())?;
            swap(
                &mut redone_text,
                edit.start,
                &edit.removed_text,
                &edit.inserted_text,
            )?;
        }

        Some(history)
    }
}

impl Editor {
    /// Отличается ли текст или его кодировка от записанного на диск.
    pub fn is_dirty(&self) -> bool {
        if self.buffer.encoding != self.disk_encoding {
            return true;
        }
        let state = self.state();
        if state == self.saved_state {
            return false;
        }
        if let Some((_, is_dirty)) = self
            .dirty_cache
            .get()
            .filter(|&(cached_state, _)| cached_state == state)
        {
            return is_dirty;
        }
        // `Rope` сначала сравнивает длину в байтах, потом куски.
        let is_dirty = self.disk_text.as_ref() != Some(&self.buffer.text);
        self.dirty_cache.set(Some((state, is_dirty)));

        is_dirty
    }

    /// Состояние текста: меняется с каждой правкой и возвращается к прежнему при её отмене.
    pub fn state(&self) -> u64 {
        self.undo.last().map_or(self.oldest_state, |edit| edit.id)
    }

    pub fn history(&self) -> EditHistory {
        EditHistory {
            undo: self.undo.clone(),
            redo: self.redo.clone(),
        }
    }

    /// Сколько шагов отмены или возврата отделяют текст от записанного на диск. `None` - записанного
    /// состояния в истории нет.
    pub fn unsaved_step_count(&self) -> Option<usize> {
        let count_steps =
            |edits: &[Arc<Edit>]| edits.iter().filter(|it| !it.undone_with_previous).count();
        if self.saved_state == self.oldest_state {
            return Some(count_steps(&self.undo));
        }
        let place = |edits: &[Arc<Edit>]| edits.iter().rposition(|it| it.id == self.saved_state);
        if let Some(saved_index) = place(&self.undo) {
            return Some(count_steps(&self.undo[saved_index + 1..]));
        }

        place(&self.redo).map(|saved_index| count_steps(&self.redo[saved_index..]))
    }

    /// См. `Command::Restore`.
    pub(super) fn restore(&mut self, text: &str, history: EditHistory) {
        self.buffer.replace(0..self.buffer.len_chars(), text);
        (self.undo, self.redo) = (history.undo, history.redo);
        self.history_size = (self.undo.iter().chain(&self.redo))
            .map(|edit| edit.size())
            .sum();
        // Из-под самой старой правки может выглядывать не пустой текст: начало истории выброшено.
        let char_count = |of: fn(&Edit) -> &String| -> usize {
            let counts = self.undo.iter().map(|edit| of(edit).chars().count());

            counts.sum()
        };
        let (inserted_length, removed_length) = (
            char_count(|it| &it.inserted_text),
            char_count(|it| &it.removed_text),
        );
        let starts_empty = self.buffer.len_chars() + removed_length == inserted_length;
        self.oldest_state = match starts_empty {
            true => 0,
            false => EDITS.fetch_add(1, Ordering::Relaxed) + 1,
        };
        self.is_typing = false;
        self.other_carets.clear();
        self.collapse_to(0);
    }

    /// Состояние, к которому вернёт повтор отменённого; `None` - повторять нечего.
    pub fn redo_state(&self) -> Option<u64> {
        let step = self.redo.last()?;
        let rest = (self.redo.iter().rev().skip(1)).take_while(|edit| edit.undone_with_previous);

        Some(rest.last().unwrap_or(step).id)
    }

    /// Выбрасывает самые старые шаги отмены, пока текста в истории больше предела. Последний шаг
    /// остаётся при любом размере. Повтору свой предел не нужен: его правки пришли из отмены, а
    /// новая правка его очищает.
    pub(super) fn trim_history(&mut self) {
        let last_step_start = (self.undo.iter())
            .rposition(|edit| !edit.undone_with_previous)
            .unwrap_or(0);
        let mut dropped_count = 0;
        while self.history_size > MAX_HISTORY_SIZE && dropped_count < last_step_start {
            let step_tail = self.undo[dropped_count + 1..]
                .iter()
                .take_while(|edit| edit.undone_with_previous);
            let end = dropped_count + 1 + step_tail.count();
            let size: usize = self.undo[dropped_count..end]
                .iter()
                .map(|edit| edit.size())
                .sum();
            self.history_size -= size;
            dropped_count = end;
        }
        if let Some(edit) = self.undo.drain(..dropped_count).next_back() {
            self.oldest_state = edit.id;
        }
    }

    pub(super) fn forget_redo(&mut self) {
        let size: usize = self.redo.drain(..).map(|edit| edit.size()).sum();
        self.history_size -= size;
    }

    pub(super) fn undo(&mut self) -> bool {
        let mut has_undone = false;
        while let Some(edit) = self.undo.pop() {
            let end = edit.start + edit.inserted_text.chars().count();
            self.buffer.replace(edit.start..end, &edit.removed_text);
            (self.caret_position, self.anchor) = (edit.position, edit.anchor);
            self.goal_column = edit.position.column;
            self.other_carets.clone_from(&edit.other_carets);
            let has_previous = edit.undone_with_previous;
            self.redo.push(edit);
            has_undone = true;
            if !has_previous {
                break;
            }
        }

        has_undone
    }

    pub(super) fn redo(&mut self) -> bool {
        let mut has_redone = false;
        while let Some(edit) = self
            .redo
            .pop_if(|edit| !has_redone || edit.undone_with_previous)
        {
            let end = edit.start + edit.removed_text.chars().count();
            self.buffer.replace(edit.start..end, &edit.inserted_text);
            self.collapse_to(edit.start + edit.inserted_text.chars().count());
            self.other_carets.clear();
            self.undo.push(edit);
            has_redone = true;
        }

        has_redone
    }

    /// Отмечает, что на диск записано состояние `state`. Возвращает, сменилось ли записанное.
    pub(super) fn mark_saved(&mut self, state: u64) -> bool {
        let encoding = self.buffer.encoding;
        let (written_text, written_encoding) = match self.last_snapshot.take() {
            Some((snapshot_state, text, encoding)) if snapshot_state == state => {
                (Some(text), encoding)
            }
            _ if state == self.state() => (Some(self.buffer.text.clone()), encoding),
            _ => (None, encoding),
        };
        self.disk_text = written_text;
        self.dirty_cache.set(None);
        let is_encoding_changed =
            std::mem::replace(&mut self.disk_encoding, written_encoding) != written_encoding;

        (std::mem::replace(&mut self.saved_state, state) != state) | is_encoding_changed
    }

    /// Было ли у этого текста состояние `state`: после одной из правок в стопках или под ними.
    /// Выброшенные из истории тоже считаются: номера состояний растут.
    pub(super) fn has_state(&self, state: u64) -> bool {
        state <= self.oldest_state
            || (self.undo.iter().chain(&self.redo)).any(|edit| edit.id == state)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Command;
    use super::super::Motion;
    use super::super::tests::{place, text};
    use super::*;
    use crate::buffer::tests::buffer;

    /// Текст и его история: прочитанная запись даёт те же отмены и возвраты.
    #[test]
    fn written_history_undoes_and_redoes_the_same_text() {
        let mut editor = Editor::new(buffer("history-text", ""));
        editor.apply(Command::Type("раз\nдва".into()));
        editor.apply(Command::SetCarets(
            [(0, 0), (1, 0)]
                .map(|(line, column)| {
                    let position = TextPosition { line, column };

                    super::super::CaretRange {
                        anchor: position,
                        position,
                    }
                })
                .into(),
        ));
        editor.apply(Command::Type("- ".into()));
        editor.apply(Command::Insert("третий".into()));
        editor.apply(Command::Undo);
        let current = text(&editor);
        let history = EditHistory::parse(&editor.history().to_text(), &current).unwrap();
        let mut restored = Editor::new(buffer("history-restored", ""));
        let command = Command::Restore {
            text: current.clone(),
            history,
        };
        assert!(restored.apply(command));
        assert!(restored.is_dirty());
        assert_eq!(text(&restored), current);
        assert!(restored.apply(Command::Redo));
        assert_eq!(text(&restored), {
            editor.apply(Command::Redo);
            text(&editor)
        });
        assert_eq!(undo_all(&mut restored), undo_all(&mut editor));
        assert_eq!(text(&restored), "");
        assert!(!restored.is_dirty());
    }

    #[test]
    fn history_of_another_text_is_refused() {
        let mut editor = Editor::new(buffer("history-foreign", ""));
        editor.apply(Command::Type("раз".into()));
        let record = editor.history().to_text();
        assert!(EditHistory::parse(&record, "раз").is_some());
        assert!(EditHistory::parse("", "что угодно").is_some());
        for broken_text in ["два", "ра", ""] {
            assert!(EditHistory::parse(&record, broken_text).is_none());
        }
        for broken_record in [
            &record[..record.len() - 1],
            "u 0 0 0 6",
            "u 0 0 0 6 0.0-9.9\nраз\n",
            "x 0 0 0 6 0.0-0.0\nраз\n",
            "u 0 0 0 5 0.0-0.0\nраз\n",
        ] {
            assert!(EditHistory::parse(broken_record, "раз").is_none());
        }
    }

    #[test]
    fn unsaved_steps_are_counted_from_the_written_state() {
        let mut editor = Editor::new(buffer("history-steps", ""));
        let insert = |editor: &mut Editor| _ = editor.apply(Command::Insert("а".into()));
        assert_eq!(editor.unsaved_step_count(), Some(0));
        insert(&mut editor);
        insert(&mut editor);
        assert_eq!(editor.unsaved_step_count(), Some(2));
        editor.apply(Command::Saved(editor.state()));
        assert_eq!(editor.unsaved_step_count(), Some(0));
        insert(&mut editor);
        assert_eq!(editor.unsaved_step_count(), Some(1));
        editor.apply(Command::Undo);
        editor.apply(Command::Undo);
        assert_eq!(
            editor.unsaved_step_count(),
            Some(1),
            "записанное - в возврате"
        );
        insert(&mut editor);
        assert_eq!(editor.unsaved_step_count(), None);
    }

    /// Заменяет весь текст буквой `letter`, повторённой столько раз, чтобы заполнить четверть
    /// предела истории: в предел входят два таких шага.
    fn replace_all(editor: &mut Editor, letter: &str) -> u64 {
        editor.apply(Command::SelectAll);
        editor.apply(Command::Insert(letter.repeat(MAX_HISTORY_SIZE / 4)));

        editor.state()
    }

    fn undo_all(editor: &mut Editor) -> usize {
        std::iter::from_fn(|| editor.apply(Command::Undo).then_some(())).count()
    }

    #[test]
    fn oldest_steps_are_dropped_over_the_size_limit() {
        let mut editor = Editor::new(buffer("history-limit", ""));
        for letter in ["a", "b"] {
            replace_all(&mut editor, letter);
        }
        assert_eq!(editor.undo.len(), 2, "предел не превышен");
        replace_all(&mut editor, "c");
        assert!(editor.history_size <= MAX_HISTORY_SIZE);
        assert_eq!(undo_all(&mut editor), 2);
        assert!(
            text(&editor).starts_with('a'),
            "к пустому тексту не вернуться"
        );
        while editor.apply(Command::Redo) {}
        assert!(text(&editor).starts_with('c'));
        assert!(editor.history_size <= MAX_HISTORY_SIZE);
        undo_all(&mut editor);
        editor.apply(Command::Type("x".into()));
        assert_eq!(
            (editor.history_size, editor.undo.len(), editor.redo.len()),
            (MAX_HISTORY_SIZE / 4 + 1, 1, 0),
            "новая правка забывает повтор вместе с его объёмом"
        );
    }

    #[test]
    fn last_step_is_kept_whatever_its_size() {
        let mut editor = Editor::new(buffer("history-big", "x"));
        editor.apply(Command::Type("y".into()));
        editor.apply(Command::Insert("z".repeat(MAX_HISTORY_SIZE + 1)));
        assert_eq!(undo_all(&mut editor), 1);
        assert_eq!(text(&editor), "yx");
    }

    #[test]
    fn step_of_several_edits_is_dropped_whole() {
        let mut editor = Editor::new(buffer("history-group", "a\na"));
        let start = |line| TextPosition { line, column: 0 };
        let end = |line| TextPosition { line, column: 1 };
        let long_text = "b".repeat(MAX_HISTORY_SIZE / 2);
        editor.apply(Command::Replace(vec![
            (start(1), end(1), "b".into()),
            (start(0), end(0), long_text),
        ]));
        editor.apply(Command::Insert("c".repeat(MAX_HISTORY_SIZE / 2)));
        assert_eq!((editor.undo.len(), undo_all(&mut editor)), (1, 1));
        assert!(text(&editor).ends_with("b\nb"));
    }

    #[test]
    fn saved_state_dropped_from_the_history_is_never_reached_again() {
        let mut editor = Editor::new(buffer("history-saved", ""));
        let saved_state = replace_all(&mut editor, "a");
        editor.apply(Command::Saved(saved_state));
        assert!(!editor.is_dirty());
        let oldest_kept_state = replace_all(&mut editor, "b");
        replace_all(&mut editor, "c");
        undo_all(&mut editor);
        assert!(!editor.is_dirty(), "записанное - под самой старой правкой");
        while editor.apply(Command::Redo) {}
        replace_all(&mut editor, "d");
        undo_all(&mut editor);
        assert_eq!(editor.state(), oldest_kept_state);
        assert!(
            editor.is_dirty(),
            "на диске текст, которого в истории уже нет"
        );
        while editor.apply(Command::Redo) {
            assert!(editor.is_dirty());
        }
        // Исходное состояние выброшено: под самой старой правкой в истории уже другое.
        editor.apply(Command::Saved(0));
        undo_all(&mut editor);
        assert!(editor.is_dirty());
    }

    #[test]
    fn write_finished_after_its_state_was_dropped_is_counted() {
        let mut editor = Editor::new(buffer("history-late", ""));
        let written_state = replace_all(&mut editor, "a");
        editor.take_snapshot();
        for letter in ["b", "c", "d"] {
            replace_all(&mut editor, letter);
        }
        assert!(editor.apply(Command::Saved(written_state)));
        assert!(editor.is_dirty());
        editor.apply(Command::SelectAll);
        editor.apply(Command::Insert("a".repeat(MAX_HISTORY_SIZE / 4)));
        assert!(!editor.is_dirty(), "текст снова тот, что записан");
        editor.apply(Command::SelectAll);
        editor.apply(Command::Delete(Motion::Left));
        assert!(editor.is_dirty(), "исходный пустой текст на диске заменён");
    }

    #[test]
    fn cursor_move_starts_a_new_undo_step() {
        let mut editor = Editor::new(buffer("steps-undo", ""));
        editor.apply(Command::Type("а".into()));
        editor.apply(Command::Type("б".into()));
        place(&mut editor, 0, 0, false);
        editor.apply(Command::Type("в".into()));

        assert_eq!(text(&editor), "ваб");
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "аб");
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "");
        assert!(!editor.apply(Command::Undo));
    }

    #[test]
    fn replace_is_one_undo_step() {
        let mut editor = Editor::new(buffer("replace", "<?php\nnew Fo"));
        editor.apply(Command::Type("x".into()));
        let position = |line, column| TextPosition { line, column };
        let edits = vec![
            (position(1, 4), position(1, 6), "Foo".to_owned()),
            (position(0, 6), position(0, 6), "\nuse A\\Foo;".to_owned()),
        ];
        assert!(editor.apply(Command::Replace(edits)));
        assert_eq!(text(&editor), "x<?php\nuse A\\Foo;\nnew Foo");
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "x<?php\nnew Fo");
        editor.apply(Command::Redo);
        assert_eq!(text(&editor), "x<?php\nuse A\\Foo;\nnew Foo");
        editor.apply(Command::Undo);
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "<?php\nnew Fo");
    }

    #[test]
    fn scroll_between_typed_characters_keeps_one_undo_step() {
        let mut editor = Editor::new(buffer("typing-scroll", "а\nб\nв"));
        editor.apply(Command::Type("x".into()));
        editor.apply(Command::Scroll(1.0));
        editor.apply(Command::Saved(0));
        editor.apply(Command::Type("y".into()));
        editor.apply(Command::Undo);

        assert_eq!(text(&editor), "а\nб\nв");
    }

    #[test]
    fn new_edit_after_undo_drops_the_redo_and_stays_dirty() {
        let mut editor = Editor::new(buffer("branch", ""));
        editor.apply(Command::Insert("а".into()));
        editor.apply(Command::Saved(editor.state()));
        editor.apply(Command::Undo);
        editor.apply(Command::Insert("б".into()));

        assert!(editor.is_dirty());
        assert!(!editor.apply(Command::Redo));
        assert_eq!(text(&editor), "б");
    }

    #[test]
    fn save_of_an_older_state_leaves_the_text_dirty() {
        let mut editor = Editor::new(buffer("stale", ""));
        editor.apply(Command::Insert("а".into()));
        let state = editor.state();
        editor.apply(Command::Insert("б".into()));
        editor.apply(Command::Saved(state));

        assert!(editor.is_dirty());
    }

    #[test]
    fn dirty_follows_the_saved_state_through_undo_and_redo() {
        let mut editor = Editor::new(buffer("dirty", "текст"));
        assert!(!editor.is_dirty());
        editor.apply(Command::Type("а".into()));
        assert!(editor.is_dirty());
        let state = editor.state();
        assert!(editor.apply(Command::Saved(state)));
        assert!(!editor.is_dirty());
        editor.apply(Command::Type("б".into()));
        assert!(editor.is_dirty());
        editor.apply(Command::Undo);
        assert!(
            editor.is_dirty(),
            "набранное подряд - одна правка, её отмена уводит от сохранённого"
        );
        editor.apply(Command::Redo);
        editor.apply(Command::Saved(editor.state()));
        editor.apply(Command::Undo);
        assert!(editor.is_dirty());
        editor.apply(Command::Redo);
        assert!(!editor.is_dirty());
    }

    #[test]
    fn saved_state_of_another_editor_is_ignored() {
        let mut first = Editor::new(buffer("saved-first", "а"));
        first.apply(Command::Type("б".into()));
        let mut second = Editor::new(buffer("saved-second", "а"));

        // Ответ записи первого редактора не делает нетронутый второй изменённым.
        assert!(!second.apply(Command::Saved(first.state())));
        assert!(!second.is_dirty());
        assert!(first.apply(Command::Saved(first.state())));
        assert!(!first.is_dirty());
        // Отменённое состояние остаётся состоянием этого же текста.
        let state = first.state();
        first.apply(Command::Undo);
        first.apply(Command::Saved(0));
        assert!(first.apply(Command::Saved(state)));
        assert!(first.is_dirty());
    }

    #[test]
    fn typing_after_a_snapshot_is_a_new_undo_step() {
        let mut editor = Editor::new(buffer("snapshot-step", ""));
        editor.apply(Command::Type("а".into()));
        let saved = editor.state();
        editor.take_snapshot();
        editor.apply(Command::Type("б".into()));

        // Запись снимка завершилась после следующей буквы: отмена возвращает к записанному.
        assert!(editor.apply(Command::Saved(saved)));
        assert!(editor.is_dirty());
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "а");
        assert!(!editor.is_dirty());
    }

    #[test]
    fn text_back_to_the_written_one_is_clean() {
        let mut editor = Editor::new(buffer("typed-erased", "текст"));
        editor.apply(Command::Type("а".into()));
        assert!(editor.is_dirty());
        editor.apply(Command::Delete(Motion::Left));
        assert_eq!(text(&editor), "текст");
        assert!(!editor.is_dirty());
        editor.apply(Command::Type("б".into()));
        editor.apply(Command::Undo);
        assert!(!editor.is_dirty());
    }

    #[test]
    fn same_length_other_text_is_dirty() {
        let mut editor = Editor::new(buffer("same-length", "ab"));
        editor.apply(Command::SelectAll);
        editor.apply(Command::Insert("ba".into()));

        assert_eq!(text(&editor), "ba");
        assert!(editor.is_dirty());
    }

    #[test]
    fn written_snapshot_becomes_the_text_on_disk() {
        let mut editor = Editor::new(buffer("written", ""));
        editor.apply(Command::Type("а".into()));
        let state = editor.state();
        editor.take_snapshot();
        editor.apply(Command::Type("б".into()));
        editor.apply(Command::Saved(state));
        assert!(editor.is_dirty());
        editor.apply(Command::Delete(Motion::Left));
        assert!(
            !editor.is_dirty(),
            "текст снова совпал с записанным снимком"
        );
        editor.apply(Command::Delete(Motion::Left));
        assert!(editor.is_dirty());
    }

    #[test]
    fn comparison_is_cached_for_the_state() {
        let mut editor = Editor::new(buffer("big", "строка\n".repeat(100_000)));
        editor.apply(Command::Type("а".into()));
        editor.apply(Command::Delete(Motion::Left));
        editor.apply(Command::Type("б".into()));
        assert!(editor.is_dirty());
        // Записанный текст подменён на текущий, но признак берётся из кэша, без нового сравнения.
        editor.disk_text = Some(editor.buffer.text.clone());
        assert!(editor.is_dirty());
    }

    #[test]
    fn fold_ends_typing_so_undo_takes_back_only_its_own_letters() {
        let mut editor = Editor::new(buffer("fold-typing", "fn a() {\n    x\n}\n"));
        place(&mut editor, 1, 5, false);
        editor.apply(Command::Type("1".into()));
        // Свёртка переносит курсор на первую строку свёрнутого, и буква там - уже другая правка.
        editor.apply(Command::Fold(0, 2));
        let first_edit = text(&editor);
        assert_ne!(first_edit, "fn a() {\n    x\n}\n");
        editor.apply(Command::Type("2".into()));
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), first_edit);
        editor.apply(Command::Undo);
        assert_eq!(text(&editor), "fn a() {\n    x\n}\n");
    }

    #[test]
    fn other_encoding_is_an_edit_until_written() {
        let mut editor = Editor::new(buffer("encode", "а"));
        let cp1251 = crate::encoding::FileEncoding::named("windows-1251").unwrap();
        assert!(editor.apply(Command::Encode(cp1251)));
        assert!(editor.is_dirty());
        let state = editor.state();
        editor.take_snapshot();
        assert!(editor.apply(Command::Saved(state)));
        assert!(!editor.is_dirty());
        assert!(!editor.apply(Command::Encode(cp1251)));
        editor.apply(Command::Encode(crate::encoding::FileEncoding::UTF8));
        assert!(editor.is_dirty());
    }
}
