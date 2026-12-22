//! Отмена и возврат, состояние текста и признак несохранённых правок.

use super::{Editor, carets::Caret};
use crate::buffer::TextPosition;

/// Предел текста в истории правок одного файла, байт. Набранное руками за день - сотни килобайт;
/// предела достигают только десятки замен или вставок по мегабайту и больше.
const MAX_HISTORY_SIZE: usize = 64 << 20;

/// Правка текста и то, что нужно для её отмены.
pub(super) struct Edit {
    pub(super) id: u64,
    /// Номер первого затронутого символа.
    pub(super) at: usize,
    pub(super) removed: String,
    pub(super) inserted: String,
    /// Курсор и якорь до правки.
    pub(super) position: TextPosition,
    pub(super) anchor: TextPosition,
    /// Остальные курсоры до правки: у первой правки команды, сделанной несколькими курсорами.
    pub(super) others: Vec<Caret>,
    /// Отменяется и возвращается вместе с правкой под ней в стопке.
    pub(super) undone_with_previous: bool,
}

impl Edit {
    fn size(&self) -> usize {
        self.removed.len() + self.inserted.len()
    }
}

impl Editor {
    /// Отличается ли текст или его кодировка от записанного на диск.
    pub fn is_dirty(&self) -> bool {
        if self.buffer.encoding != self.disk_encoding {
            return true;
        }
        let state = self.state();
        if state == self.saved {
            return false;
        }
        if let Some((_, dirty)) = self.dirty_cache.get().filter(|&(known, _)| known == state) {
            return dirty;
        }
        // Сравнение `Rope` - сначала длина в байтах, потом куски.
        let dirty = self.disk_text.as_ref() != Some(&self.buffer.text);
        self.dirty_cache.set(Some((state, dirty)));

        dirty
    }

    /// Состояние текста: меняется с каждой правкой и возвращается к прежнему при её отмене.
    pub fn state(&self) -> u64 {
        self.undo.last().map_or(self.oldest_state, |edit| edit.id)
    }

    /// Выбрасывает самые старые шаги отмены, пока текста в истории больше предела. Последний шаг
    /// остаётся, какой бы он ни был. Повтору свой предел не нужен: его правки пришли из отмены, а
    /// новая правка его очищает.
    pub(super) fn trim_history(&mut self) {
        let last_step = (self.undo.iter())
            .rposition(|edit| !edit.undone_with_previous)
            .unwrap_or(0);
        let mut dropped = 0;
        while self.history_size > MAX_HISTORY_SIZE && dropped < last_step {
            let step = self.undo[dropped + 1..]
                .iter()
                .take_while(|edit| edit.undone_with_previous);
            let end = dropped + 1 + step.count();
            let size: usize = self.undo[dropped..end].iter().map(Edit::size).sum();
            self.history_size -= size;
            dropped = end;
        }
        if let Some(edit) = self.undo.drain(..dropped).next_back() {
            self.oldest_state = edit.id;
        }
    }

    pub(super) fn forget_redo(&mut self) {
        let size: usize = self.redo.drain(..).map(|edit| edit.size()).sum();
        self.history_size -= size;
    }

    pub(super) fn undo(&mut self) -> bool {
        let mut undone = false;
        while let Some(edit) = self.undo.pop() {
            let end = edit.at + edit.inserted.chars().count();
            self.buffer.replace(edit.at..end, &edit.removed);
            (self.caret_position, self.anchor) = (edit.position, edit.anchor);
            self.goal_column = edit.position.column;
            self.other_carets.clone_from(&edit.others);
            let joined = edit.undone_with_previous;
            self.redo.push(edit);
            undone = true;
            if !joined {
                break;
            }
        }

        undone
    }

    pub(super) fn redo(&mut self) -> bool {
        let mut redone = false;
        while let Some(edit) = self
            .redo
            .pop_if(|edit| !redone || edit.undone_with_previous)
        {
            let end = edit.at + edit.removed.chars().count();
            self.buffer.replace(edit.at..end, &edit.inserted);
            self.collapse_to(edit.at + edit.inserted.chars().count());
            self.other_carets.clear();
            self.undo.push(edit);
            redone = true;
        }

        redone
    }

    /// Записано состояние `state`; возвращает, сменилось ли записанное.
    pub(super) fn saved(&mut self, state: u64) -> bool {
        let encoding = self.buffer.encoding;
        let (written, written_in) = match self.last_snapshot.take() {
            Some((taken, text, encoding)) if taken == state => (Some(text), encoding),
            _ if state == self.state() => (Some(self.buffer.text.clone()), encoding),
            _ => (None, encoding),
        };
        self.disk_text = written;
        self.dirty_cache.set(None);
        let recoded = std::mem::replace(&mut self.disk_encoding, written_in) != written_in;

        (std::mem::replace(&mut self.saved, state) != state) | recoded
    }

    /// Было ли у этого текста состояние `state`: после одной из правок в стопках, под ними или
    /// выброшенное - номера состояний растут.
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

    /// Правка заменяет весь текст буквой `sign`, повторённой в четверть предела истории раз: в
    /// предел входят два таких шага.
    fn replace_all(editor: &mut Editor, sign: &str) -> u64 {
        editor.apply(Command::SelectAll);
        editor.apply(Command::Insert(sign.repeat(MAX_HISTORY_SIZE / 4)));

        editor.state()
    }

    fn undo_all(editor: &mut Editor) -> usize {
        std::iter::from_fn(|| editor.apply(Command::Undo).then_some(())).count()
    }

    #[test]
    fn oldest_steps_are_dropped_over_the_size_limit() {
        let mut editor = Editor::new(buffer("history-limit", ""));
        for sign in ["a", "b"] {
            replace_all(&mut editor, sign);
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
        let big = "b".repeat(MAX_HISTORY_SIZE / 2);
        editor.apply(Command::Replace(vec![
            (start(1), end(1), "b".into()),
            (start(0), end(0), big),
        ]));
        editor.apply(Command::Insert("c".repeat(MAX_HISTORY_SIZE / 2)));
        assert_eq!((editor.undo.len(), undo_all(&mut editor)), (1, 1));
        assert!(text(&editor).ends_with("b\nb"));
    }

    #[test]
    fn saved_state_dropped_from_the_history_is_never_reached_again() {
        let mut editor = Editor::new(buffer("history-saved", ""));
        let first = replace_all(&mut editor, "a");
        editor.apply(Command::Saved(first));
        assert!(!editor.is_dirty());
        let kept = replace_all(&mut editor, "b");
        replace_all(&mut editor, "c");
        undo_all(&mut editor);
        assert!(!editor.is_dirty(), "записанное - под самой старой правкой");
        while editor.apply(Command::Redo) {}
        replace_all(&mut editor, "d");
        undo_all(&mut editor);
        assert_eq!(editor.state(), kept);
        assert!(
            editor.is_dirty(),
            "на диске текст, которого в истории уже нет"
        );
        while editor.apply(Command::Redo) {
            assert!(editor.is_dirty());
        }
        // Исходное состояние выброшено: низ истории - уже не оно.
        editor.apply(Command::Saved(0));
        undo_all(&mut editor);
        assert!(editor.is_dirty());
    }

    #[test]
    fn write_finished_after_its_state_was_dropped_is_counted() {
        let mut editor = Editor::new(buffer("history-late", ""));
        let written = replace_all(&mut editor, "a");
        editor.take_snapshot();
        for sign in ["b", "c", "d"] {
            replace_all(&mut editor, sign);
        }
        assert!(editor.apply(Command::Saved(written)));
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
        let at = |line, column| TextPosition { line, column };
        let edits = vec![
            (at(1, 4), at(1, 6), "Foo".to_owned()),
            (at(0, 6), at(0, 6), "\nuse A\\Foo;".to_owned()),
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
        // Отменённое состояние остаётся своим.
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
        let mut editor = Editor::new(buffer("big", &"строка\n".repeat(100_000)));
        editor.apply(Command::Type("а".into()));
        editor.apply(Command::Delete(Motion::Left));
        editor.apply(Command::Type("б".into()));
        assert!(editor.is_dirty());
        // Записанный текст подменён на текущий: признак берётся из кэша, без нового сравнения.
        editor.disk_text = Some(editor.buffer.text.clone());
        assert!(editor.is_dirty());
    }

    #[test]
    fn fold_ends_typing_so_undo_takes_back_only_its_own_letters() {
        let mut editor = Editor::new(buffer("fold-typing", "fn a() {\n    x\n}\n"));
        place(&mut editor, 1, 5, false);
        editor.apply(Command::Type("1".into()));
        // Свёртка переносит курсор на строку заголовка; буква там - уже другая правка.
        editor.apply(Command::Fold(0, 2));
        editor.apply(Command::Type("2".into()));
        editor.apply(Command::Undo);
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
