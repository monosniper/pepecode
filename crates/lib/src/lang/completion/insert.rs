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

/// Слова языков, которые сами по себе значение или команда: пробел за ними не нужен.
const COMPLETE_WORDS: [&str; 13] = [
    "break",
    "continue",
    "false",
    "nil",
    "none",
    "null",
    "nullptr",
    "pass",
    "self",
    "super",
    "this",
    "true",
    "undefined",
];

/// Нужен ли пробел за вариантом `candidate`, если за словом стоит `next`. Готовый шаблон с местом
/// курсора сервер уже дополнил сам, а перед закрывающим знаком продолжения не будет.
fn needs_space(candidate: &Candidate, next: Option<char>) -> bool {
    let text = &candidate.text;
    let is_complete = COMPLETE_WORDS.contains(&text.to_lowercase().as_str());
    let is_closed = next.is_some_and(|next| ")]},;:.?".contains(next));

    candidate.keyword
        && candidate.caret.is_none()
        && text.ends_with(char::is_alphanumeric)
        && !is_complete
        && !is_closed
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
    // Вариант заменяет слово целиком: и набранное начало, и хвост справа от курсора. Сервер знает
    // имена, где слово редактора кончается раньше: `foo-bar` в строке.
    let word_end = (word_end(&line, position.column))
        .max(position.column + candidate.tail)
        .min(line.chars().count());
    // Пробел после ключевого слова заменяет уже стоящий за словом, и курсор встаёт за ним.
    let next = line.chars().nth(word_end);
    let text = match needs_space(candidate, next) {
        true => format!("{} ", candidate.text),
        false => candidate.text.clone(),
    };
    let has_space = candidate.keyword && text.ends_with(' ') && next == Some(' ');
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

    /// Текст первой строки `line` после вставки ключевого слова `word` у столбца `column` и место за
    /// вставленным. `caret` - место курсора в шаблоне сервера.
    fn with_keyword(
        (word, caret): (&str, Option<(usize, usize)>),
        line: &str,
        column: usize,
    ) -> (String, usize) {
        let directory = TempDir::new("insert-keyword");
        let path = directory.join("a.rs");
        std::fs::write(&path, line).unwrap();
        let snapshot = pepe_core::Buffer::open(&path).unwrap().snapshot();
        let candidate = Candidate {
            label: word.into(),
            hint: String::new(),
            filter: word.into(),
            text: word.into(),
            caret,
            from: None,
            to: None,
            tail: 0,
            keyword: true,
            phrase: false,
            kind: None,
            edits: Vec::new(),
        };
        let candidates = CandidateList {
            file: path,
            line: 0,
            start: line
                .rfind('(')
                .filter(|at| *at < column)
                .map_or(0, |at| at + 1),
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
        let before: String = line.chars().take(start.column).collect();
        let rest: String = line.chars().skip(end.column).collect();

        (
            format!("{before}{text}{rest}"),
            start.column + text.chars().count(),
        )
    }

    #[test]
    fn space_after_a_keyword_is_not_doubled() {
        let with_if = |line, column| with_keyword(("if", None), line, column);
        assert_eq!(with_if("i", 1), ("if ".into(), 3));
        assert_eq!(with_if("i x", 1), ("if x".into(), 3));
        assert_eq!(with_if("i(x", 1), ("if (x".into(), 3));
        assert_eq!(with_keyword(("let ", None), "l x", 1), ("let x".into(), 4));
    }

    #[test]
    fn space_is_not_added_after_a_whole_expression() {
        let inserted = |word, line, column| with_keyword((word, None), line, column).0;
        assert_eq!(inserted("true", "foo(tr)", 6), "foo(true)");
        assert_eq!(inserted("self", "se", 2), "self");
        assert_eq!(inserted("return", "(re)", 3), "(return)");
        // Шаблон `return $0;`.
        let template = with_keyword(("return ;", Some((7, 7))), "re", 2).0;
        assert_eq!(template, "return ;");
    }

    /// Имя с дефисом сервер заменяет целиком, где бы в нём ни стоял курсор.
    #[test]
    fn whole_name_known_to_the_server_is_replaced() {
        let directory = TempDir::new("insert-tail");
        let path = directory.join("a.ts");
        let inserted = |line: &str, column, tail| {
            std::fs::write(&path, line).unwrap();
            let mut editor = pepe_core::Editor::new(pepe_core::Buffer::open(&path).unwrap());
            let candidate = Candidate {
                label: "foo-bar-baz".into(),
                hint: String::new(),
                filter: "foo-bar-baz".into(),
                text: "foo-bar-baz".into(),
                caret: None,
                from: Some(3),
                to: None,
                tail,
                keyword: false,
                phrase: false,
                kind: None,
                edits: Vec::new(),
            };
            let candidates = CandidateList {
                file: path.clone(),
                line: 0,
                start: 3,
                items: Vec::new(),
            };
            let position = TextPosition { line: 0, column };
            let snapshot = editor.take_snapshot();
            let insertion = insertion(&snapshot, position, &candidates, &candidate);
            let Some(Ok(insertion)) = insertion else {
                panic!("вставки нет");
            };
            editor.apply(pepe_core::Command::Replace(insertion.all));

            editor.take_snapshot().text()
        };
        assert_eq!(inserted("x '-foo-bar-baz'", 7, 8), "x 'foo-bar-baz'");
        assert_eq!(inserted("x 'foo-bar-baz'", 6, 8), "x 'foo-bar-baz'");
        // Сервер назвал меньше, чем слово редактора: заменяется слово.
        assert_eq!(inserted("x 'foobar'", 6, 0), "x 'foo-bar-baz'");
        // Строку за это время укоротили.
        assert_eq!(inserted("x 'foo", 6, 8), "x 'foo-bar-baz");
    }
}
