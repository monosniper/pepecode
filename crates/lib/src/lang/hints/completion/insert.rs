//! Вставка варианта дополнения: правки сервера в других местах и замена слова у курсора.

use pepe_core::{Cursor, Snapshot};

use super::{Candidate, CandidateList, cursor_after_edit, word_end};

/// Правка текста: начало, конец, новый текст.
type Edit = (Cursor, Cursor, String);

/// Вставка варианта: все правки с конца файла к началу, начало вставленного слова и его текст.
pub struct Insertion {
    pub all: Vec<Edit>,
    pub word: Cursor,
    pub text: String,
}

/// Правка сервера задевает заменяемое слово.
pub struct EditOverlap;

/// Вставка варианта `item` списка `completing` в текст `snapshot` с курсором `cursor`; `None` -
/// курсор ушёл со строки списка или файл другой.
pub fn insertion(
    snapshot: &Snapshot,
    cursor: Cursor,
    completing: &CandidateList,
    item: &Candidate,
) -> Option<Result<Insertion, EditOverlap>> {
    if snapshot.path() != completing.file || cursor.line != completing.line {
        return None;
    }
    // Позиции сервера - в единицах UTF-16. Правки в других местах (импорт класса) идут
    // с конца файла к началу: место каждой следующей ими не сдвигается, а заменяемое слово
    // сдвигается правками перед ним.
    let chars = |at: Cursor| Cursor {
        line: at.line,
        column: match at.line < snapshot.line_count() {
            true => crate::lsp::column(&snapshot.line(at.line), at.column),
            false => at.column,
        },
    };
    let from = (item.from).map(|units| {
        chars(Cursor {
            line: cursor.line,
            column: units,
        })
        .column
    });
    let at = |cursor: Cursor| (cursor.line, cursor.column);
    let mut edits: Vec<(Cursor, Cursor, String)> = (item.edits.iter())
        .map(|(start, end, text)| (chars(*start), chars(*end), text.clone()))
        .collect();
    edits.sort_by_key(|(start, stop, _)| std::cmp::Reverse((at(*start), at(*stop))));
    let mut word = Cursor {
        line: cursor.line,
        column: from.unwrap_or(completing.start).min(cursor.column),
    };
    let line = snapshot.line(cursor.line);
    // Переменная PHP вставляется с символом `$`, который уже набран перед словом.
    let typed: String = line.chars().take(word.column).collect();
    if from.is_none() && item.text.starts_with('$') && typed.ends_with('$') {
        word.column -= 1;
    }
    // Вариант заменяет слово целиком: и набранное начало, и хвост справа от курсора.
    let end = Cursor {
        line: cursor.line,
        column: word_end(&line, cursor.column),
    };
    let touches =
        |(start, stop, _): &(Cursor, Cursor, String)| at(*start) < at(end) && at(*stop) > at(word);
    if edits.iter().any(touches) {
        return Some(Err(EditOverlap));
    }
    let text = match item.keyword {
        true => format!("{} ", item.text),
        false => item.text.clone(),
    };
    let mut all = edits.clone();
    all.push((word, end, text.clone()));
    all.sort_by_key(|(start, stop, _)| std::cmp::Reverse((at(*start), at(*stop))));
    // Слово сдвигают правки перед ним; правка за курсором его не сдвигает, даже вставка
    // прямо у курсора.
    for edit in &edits {
        if at(edit.1) <= at(word) {
            word = cursor_after_edit(word, edit);
        }
    }

    Some(Ok(Insertion { all, word, text }))
}
