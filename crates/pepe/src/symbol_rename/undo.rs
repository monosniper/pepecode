//! Отмена переименования во всех файлах разом и его возврат. Открытые тексты возвращает их история
//! правок, а если текст с тех пор правили - обратная замена имени. Закрытые файлы читаются и
//! пишутся; изменённый с тех пор файл без вопроса не трогается.

use std::cmp::Reverse;

use pepe_core::{
    Command, Snapshot, TextPosition,
    diff::{LineChange, line_changes},
    visible_path,
};
use pepe_lib::infra::failure::Failure;
use pepe_ui::text::{Phrase, UiText, shown};

use super::{
    PendingWrites, SymbolRename, WritesPurpose,
    msg::{ClosedFile, PlaceChange, RecordedFile, RestoreRequest, RestoredFile, SymbolRenameMsg},
    plan::Edit,
};
use crate::{
    disk::msg::{AskedFile, ClosedFileWrite},
    exec::{
        Cx,
        view::WorkRank,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    system::System,
    texts::{msg::TextsMsg, view::Text},
};

const RESTORE: RequestSlot = RequestSlot::new("rename undo");

/// Переименование, которое отменяется одним разом.
#[derive(Debug, Default)]
pub(super) struct RenameRecord {
    pub(super) files: Vec<RecordedFile>,
    /// Среди них были открытые тексты: в их истории есть общая правка.
    pub(super) has_open_texts: bool,
    pub(super) is_undone: bool,
}

/// Где в строке `current` стоят символы `start..end` строки `known_text`, если правили не их: совпадать
/// должно всё до них вместе с ними или всё после.
fn shifted_columns(
    known_text: &str,
    current: &str,
    (start, end): (usize, usize),
) -> Option<(usize, usize)> {
    let (known_chars, current): (Vec<char>, Vec<char>) =
        (known_text.chars().collect(), current.chars().collect());
    let same = |(a, b): &(&char, &char)| a == b;
    if end <= known_chars.iter().zip(&current).take_while(same).count() {
        return Some((start, end));
    }
    let both_from_end = known_chars.iter().rev().zip(current.iter().rev());
    let suffix = both_from_end.take_while(same).count();
    let shifted_column = |column: usize| (column + current.len()).checked_sub(known_chars.len());

    (start + suffix >= known_chars.len())
        .then(|| shifted_column(start).zip(shifted_column(end)))
        .flatten()
}

/// Где в тексте `current` стоит то, что в тексте `known_snapshot` стояло между `place`; `None` - эти символы
/// с тех пор правили. `changes` - чем тексты отличаются, `taken_edits` - места, уже найденные для других.
fn shifted_place(
    (known_snapshot, current): (&Snapshot, &Snapshot),
    changes: &[LineChange],
    (start, end): (TextPosition, TextPosition),
    taken_edits: &[Edit],
) -> Option<(TextPosition, TextPosition)> {
    let position = |line: usize, column| TextPosition { line, column };
    let is_touched =
        |change: &&LineChange| change.old.start <= end.line && start.line < change.old.end;
    let Some(change) = changes.iter().find(is_touched) else {
        let passed_changes = changes
            .iter()
            .take_while(|change| change.old.end <= start.line);
        let line = passed_changes.last().map_or(start.line, |change| {
            start.line - change.old.end + change.new.end
        });

        return Some((
            position(line, start.column),
            position(line + end.line - start.line, end.column),
        ));
    };
    if start.line != end.line {
        return None;
    }
    // Строк поровну - у каждой своя пара, иначе подходит любая строка изменения.
    let lines = match change.old.len() == change.new.len() {
        true => {
            let line = change.new.start + start.line - change.old.start;

            line..line + 1
        }
        false => change.new.clone(),
    };
    let known_line = known_snapshot.line(start.line);
    let mut places = lines.filter_map(|line| {
        let columns = (start.column, end.column);
        let (from, to) = shifted_columns(&known_line, &current.line(line), columns)?;

        Some((position(line, from), position(line, to)))
    });

    places.find(|(from, _)| taken_edits.iter().all(|(start, ..)| start != from))
}

impl RecordedFile {
    /// Каким файл стал после переименования (`is_redo` - после отмены) и каким станет снова.
    fn sides(&self, is_redo: bool) -> (&Snapshot, &Snapshot) {
        match is_redo {
            true => (&self.old_snapshot, &self.new_snapshot),
            false => (&self.new_snapshot, &self.old_snapshot),
        }
    }

    /// Правки, которые вернут имя в тексте `current`, хотя его с тех пор правили, и сколько мест
    /// вернуть нельзя: сами имена изменены.
    pub(super) fn reverse_edits(&self, current: &Snapshot, is_redo: bool) -> (Vec<Edit>, usize) {
        let (known_snapshot, _) = self.sides(is_redo);
        let changes = line_changes(known_snapshot, current);
        let mut missed = 0;
        let mut edits: Vec<Edit> = Vec::new();
        for PlaceChange {
            old,
            old_text,
            new,
            new_text,
        } in self.changes.iter().rev()
        {
            let (place, text) = match is_redo {
                true => (*old, new_text),
                false => (*new, old_text),
            };
            match shifted_place((known_snapshot, current), &changes, place, &edits) {
                Some((start, end)) => edits.push((start, end, text.clone())),
                None => missed += 1,
            }
        }
        edits.sort_by_key(|(start, ..)| Reverse(*start));

        (edits, missed)
    }

    /// Что делать с закрытым файлом: он как после переименования, уже вернулся или изменён с тех
    /// пор.
    fn restored(&self, system: &dyn System, is_redo: bool) -> RestoredFile {
        let path = self.path.clone();
        let (known_snapshot, target) = self.sides(is_redo);
        let (buffer, stamp) = match system.read(&path, None) {
            Ok(read) => read,
            Err(error) => {
                let failure = Failure::from(error).of(Phrase::NotRead(shown(visible_path(&path))));

                return RestoredFile::Failed(failure);
            }
        };
        if buffer.same_as(target) {
            return RestoredFile::Same;
        }
        let write = |snapshot: Snapshot| ClosedFile {
            write: ClosedFileWrite {
                snapshot,
                read_file: AskedFile(Some(stamp)),
            },
            record: self.clone(),
        };
        if buffer.same_as(known_snapshot) {
            return RestoredFile::Ready(write(target.clone()));
        }
        let current = buffer.snapshot();
        let (edits, missed) = self.reverse_edits(&current, is_redo);

        RestoredFile::Changed(write(super::plan::apply_edits(&current, edits)), missed)
    }
}

impl SymbolRename {
    /// Отменяет или возвращает переименование во всех файлах. Если о нём уже не помнят или отменено
    /// оно не здесь, меняется только спросивший текст.
    pub(super) fn restore(&mut self, request: RestoreRequest, cx: &mut Cx<Self>) {
        let RestoreRequest {
            group,
            ref path,
            is_redo,
        } = request;
        let undo_together = |path: &std::path::PathBuf| {
            TextsMsg::UndoTogether(RestoreRequest {
                group,
                path: path.clone(),
                is_redo,
            })
        };
        let is_known = (self.records.get(&group)).is_some_and(|record| record.is_undone == is_redo);
        if !is_known {
            return cx.send(undo_together(path));
        }
        // Файлы ещё пишутся: отменять их рано.
        if self.writes.is_some() {
            self.waiting_restore = Some(request);
            return;
        }
        let Some(record) = self.records.get_mut(&group) else {
            return;
        };
        record.is_undone = !is_redo;
        let (open, closed): (Vec<_>, Vec<_>) =
            (record.files.iter().cloned()).partition(|file| cx.read::<Text>(&file.path).is_some());
        if !open.iter().any(|file| file.path == *path) {
            cx.send(undo_together(path));
        }
        self.writes = Some(PendingWrites {
            purpose: WritesPurpose::Restore { is_redo },
            files: open.len(),
            ..PendingWrites::default()
        });
        for file in open {
            cx.send(undo_together(&file.path));
        }
        if closed.is_empty() {
            return self.finish_writes(cx);
        }
        let query = Query::new(WorkQueue::Reads, move |system| {
            let restored = closed.iter().map(|file| file.restored(system, is_redo));

            restored.collect::<Vec<_>>()
        });
        let query = query
            .in_slot(RESTORE)
            .shown(UiText::WorkSaving, WorkRank::Requested);
        cx.query(query, SymbolRenameMsg::Restored);
    }

    /// Текст правили после переименования: имя в нём возвращает обратная замена.
    pub(super) fn restore_edited(&mut self, request: &RestoreRequest, cx: &mut Cx<Self>) {
        let file = (self.records.get(&request.group))
            .and_then(|record| record.files.iter().find(|file| file.path == request.path));
        let (Some(file), Some(text)) = (file, cx.read::<Text>(&request.path)) else {
            return;
        };
        let (edits, missed) = file.reverse_edits(&text.snapshot, request.is_redo);
        let revision = text.revision();
        if missed > 0 {
            let error = names_edited(&request.path, missed);
            match &mut self.writes {
                Some(writes) => writes.errors.push(error),
                None => cx.tell_failure(UiText::WorkReplacing, error),
            }
        }
        if !edits.is_empty() {
            cx.send(TextsMsg::Edit {
                path: request.path.clone(),
                revision,
                command: Command::ReplaceElsewhere(edits),
                reveal: false,
            });
        }
    }

    /// Закрытые файлы прочитаны: прежние пишутся сразу, а об изменённых с тех пор спрашивают.
    pub(super) fn restored(&mut self, answer: Answer<Vec<RestoredFile>>, cx: &mut Cx<Self>) {
        let files = match answer {
            Answer::Fresh(files) | Answer::Cached(files) => files,
            Answer::Failed => {
                vec![RestoredFile::Failed(UiText::InternalError.into())]
            }
        };
        let Some(writes) = &mut self.writes else {
            return;
        };
        let mut ready_files = Vec::new();
        for file in files {
            match file {
                RestoredFile::Same => {}
                RestoredFile::Ready(file) => ready_files.push(file),
                RestoredFile::Changed(file, missed) => {
                    if missed > 0 {
                        writes.errors.push(names_edited(file.path(), missed));
                    }
                    if missed < file.record.changes.len() {
                        writes.changed_files.push(file);
                    }
                }
                RestoredFile::Failed(error) => writes.errors.push(error),
            }
        }
        self.write_files(ready_files, cx);
    }
}

/// Имена в файле `path` изменены после переименования, и `count` из них не вернуть.
fn names_edited(path: &std::path::Path, count: usize) -> Failure {
    let path = shown(visible_path(path));

    Phrase::NamesEdited { path, count }.into()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use pepe_core::Buffer;

    use super::*;

    fn text(text: &str) -> Snapshot {
        Buffer::decoded(Path::new("a"), text.as_bytes(), None).snapshot()
    }

    /// Имя возвращается и в тексте, который с тех пор правили вокруг него, а изменённое имя
    /// считается потерянным.
    #[test]
    fn names_come_back_in_an_edited_text() {
        let place = |line, column| TextPosition { line, column };
        let change = |line, column| PlaceChange {
            old: (place(line, column), place(line, column + 5)),
            old_text: "alpha".into(),
            new: (place(line, column), place(line, column + 4)),
            new_text: "beta".into(),
        };
        let file = RecordedFile {
            path: "a".into(),
            old_snapshot: text("alpha()\nx alpha y\nalpha\n"),
            new_snapshot: text("beta()\nx beta y\nbeta\n"),
            changes: vec![change(0, 0), change(1, 2), change(2, 0)],
        };
        for (current, expected, expected_missed) in [
            ("beta()\nx beta y\nbeta\n", "alpha()\nx alpha y\nalpha\n", 0),
            (
                "новое\nbeta(1)\nx beta y\nbeta\n",
                "новое\nalpha(1)\nx alpha y\nalpha\n",
                0,
            ),
            (
                "beta()\nxxx beta y\nbetas\n",
                "alpha()\nxxx alpha y\nalphas\n",
                0,
            ),
            ("beta()\nx bta y\nbeta\n", "alpha()\nx bta y\nalpha\n", 1),
        ] {
            let current = text(current);
            let (edits, missed) = file.reverse_edits(&current, false);
            assert_eq!(missed, expected_missed, "{}", current.text());
            let restored = super::super::plan::apply_edits(&current, edits);
            assert_eq!(restored.text(), expected);
        }
        let (edits, _) = file.reverse_edits(&file.old_snapshot, true);
        let renamed_again = super::super::plan::apply_edits(&file.old_snapshot, edits);
        assert_eq!(renamed_again.text(), file.new_snapshot.text());
    }
}
