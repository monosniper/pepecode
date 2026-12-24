//! Вставка варианта дополнения: правки сервера в других местах и замена слова у курсора.

use pepe_core::{Snapshot, TextPosition};

use super::{Candidate, CandidateList, position_after_replacement, word_end};

/// Правка текста: начало, конец, новый текст.
type Edit = (TextPosition, TextPosition, String);

/// Вставка варианта: все правки с конца файла к началу, начало вставленного слова и его текст.
pub struct Insertion {
    pub all: Vec<Edit>,
    pub word: TextPosition,
    pub text: String,
}

/// Правка сервера задевает заменяемое слово.
pub struct EditOverlap;

/// Вставка варианта `candidate` списка `candidates` в текст `snapshot` с курсором `position`;
/// `None` - курсор ушёл со строки списка или файл другой.
pub fn insertion(
    snapshot: &Snapshot,
    position: TextPosition,
    candidates: &CandidateList,
    candidate: &Candidate,
) -> Option<Result<Insertion, EditOverlap>> {
    if snapshot.path() != candidates.file || position.line != candidates.line {
        return None;
    }
    // Позиции сервера - в единицах UTF-16. Правки в других местах (импорт класса) идут
    // с конца файла к началу: место каждой следующей ими не сдвигается, а заменяемое слово
    // сдвигается правками перед ним.
    let char_position = |utf16_position: TextPosition| TextPosition {
        line: utf16_position.line,
        column: match utf16_position.line < snapshot.line_count() {
            true => crate::lsp::column(&snapshot.line(utf16_position.line), utf16_position.column),
            false => utf16_position.column,
        },
    };
    let server_column = (candidate.from).map(|units| {
        char_position(TextPosition {
            line: position.line,
            column: units,
        })
        .column
    });
    let sort_key = |position: TextPosition| (position.line, position.column);
    let mut edits: Vec<(TextPosition, TextPosition, String)> = (candidate.edits.iter())
        .map(|(edit_start, replaced_end, text)| {
            (
                char_position(*edit_start),
                char_position(*replaced_end),
                text.clone(),
            )
        })
        .collect();
    edits.sort_by_key(|(edit_start, edit_end, _)| {
        std::cmp::Reverse((sort_key(*edit_start), sort_key(*edit_end)))
    });
    let mut word_start = TextPosition {
        line: position.line,
        column: server_column
            .unwrap_or(candidates.start)
            .min(position.column),
    };
    let line = snapshot.line(position.line);
    // Переменная PHP вставляется с символом `$`, который уже набран перед словом.
    let line_before_word: String = line.chars().take(word_start.column).collect();
    if server_column.is_none() && candidate.text.starts_with('$') && line_before_word.ends_with('$')
    {
        word_start.column -= 1;
    }
    // Вариант заменяет слово целиком: и набранное начало, и хвост справа от курсора.
    let word_end = word_end(&line, position.column);
    // После ключевого слова ставится пробел; уже стоящий за словом заменяется им же, и курсор
    // встаёт за ним.
    let has_space = candidate.keyword && line.chars().nth(word_end) == Some(' ');
    let replaced_end = TextPosition {
        line: position.line,
        column: word_end + usize::from(has_space),
    };
    let overlaps_word = |(edit_start, edit_end, _): &(TextPosition, TextPosition, String)| {
        sort_key(*edit_start) < sort_key(replaced_end) && sort_key(*edit_end) > sort_key(word_start)
    };
    if edits.iter().any(overlaps_word) {
        return Some(Err(EditOverlap));
    }
    let text = match candidate.keyword {
        true => format!("{} ", candidate.text),
        false => candidate.text.clone(),
    };
    let mut all_edits = edits.clone();
    all_edits.push((word_start, replaced_end, text.clone()));
    all_edits.sort_by_key(|(edit_start, edit_end, _)| {
        std::cmp::Reverse((sort_key(*edit_start), sort_key(*edit_end)))
    });
    // Слово сдвигают правки перед ним; правка за курсором его не сдвигает, даже вставка
    // прямо у курсора.
    for edit in &edits {
        if sort_key(edit.1) <= sort_key(word_start) {
            word_start = position_after_replacement(word_start, edit);
        }
    }

    Some(Ok(Insertion {
        all: all_edits,
        word: word_start,
        text,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::util::TempDir;

    /// Текст первой строки `line` после вставки ключевого слова `if` у столбца `column` и место за
    /// вставленным.
    fn with_keyword(line: &str, column: usize) -> (String, usize) {
        let directory = TempDir::new("insert-keyword");
        let path = directory.join("a.rs");
        std::fs::write(&path, line).unwrap();
        let snapshot = pepe_core::Buffer::open(&path).unwrap().snapshot();
        let candidate = Candidate {
            label: "if".into(),
            hint: String::new(),
            filter: "if".into(),
            text: "if".into(),
            caret: None,
            from: None,
            keyword: true,
            phrase: false,
            kind: None,
            edits: Vec::new(),
        };
        let candidates = CandidateList {
            file: path,
            line: 0,
            start: 0,
            items: Vec::new(),
        };
        let position = TextPosition { line: 0, column };
        let insertion = insertion(&snapshot, position, &candidates, &candidate);
        let Some(Ok(insertion)) = insertion else {
            panic!("вставки нет");
        };
        let [(start, end, text)] = &insertion.all[..] else {
            panic!("{:?}", insertion.all);
        };
        let rest: String = line.chars().skip(end.column).collect();

        (format!("{text}{rest}"), start.column + text.chars().count())
    }

    #[test]
    fn space_after_a_keyword_is_not_doubled() {
        assert_eq!(with_keyword("i", 1), ("if ".into(), 3));
        assert_eq!(with_keyword("i x", 1), ("if x".into(), 3));
        assert_eq!(with_keyword("i(x", 1), ("if (x".into(), 3));
    }
}
