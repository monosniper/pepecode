//! Варианты дополнения: собираются из слов и фраз файла (`words`) и ответа сервера (`server`),
//! сужаются по набранному (`typed`) и вставляются в текст (`insert`).

use std::path::PathBuf;

use lsp_types::CompletionItemKind;
use pepe_core::{TextPosition, is_word};

pub mod insert;
pub mod server;
pub mod typed;
pub mod words;

/// Вариант дополнения.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub label: String,
    pub hint: String,
    /// Текст, по которому вариант сравнивается с набранным.
    pub filter: String,
    /// Что встаёт вместо набранного начала слова.
    pub text: String,
    /// Где встаёт курсор после вставки: от и до (выделение) в символах от начала `text`.
    pub caret: Option<(usize, usize)>,
    /// Колонка, с которой заменяется набранное, если сервер назвал её сам.
    pub from: Option<usize>,
    /// Конец заменяемого, который назвал сервер: в единицах UTF-16, в строке его ответа.
    pub to: Option<usize>,
    /// Сколько символов за курсором заменяется, что бы там ни стояло; даёт `measure_tails`.
    pub tail: usize,
    /// Ключевое слово: после него ставится пробел.
    pub keyword: bool,
    /// Фраза кода, развёрнутая из сокращения.
    pub phrase: bool,
    /// Вид, который назвал языковой сервер; у слов файла его нет.
    pub kind: Option<CompletionItemKind>,
    /// Правки в других местах файла (импорт класса): начало, конец и текст.
    pub edits: Vec<(TextPosition, TextPosition, String)>,
}

/// Список дополнения у `Popup`: файл, строка, начало слова, варианты по порядку строк.
#[derive(Debug)]
pub struct CandidateList {
    pub file: PathBuf,
    pub line: usize,
    pub start: usize,
    pub items: Vec<Candidate>,
}

/// Колонка конца слова, в котором стоит колонка `column` строки `line`.
fn word_end(line: &str, column: usize) -> usize {
    column
        + line
            .chars()
            .skip(column)
            .take_while(|&sign| is_word(sign))
            .count()
}

/// Место `position` после правки `edit` (начало, конец и новый текст), которая кончается не позже
/// него; правка после места его не сдвигает.
fn position_after_replacement(
    position: TextPosition,
    (start, end, text): &(TextPosition, TextPosition, String),
) -> TextPosition {
    if (position.line, position.column) < (end.line, end.column) {
        return position;
    }
    let new_end = position_after_text(*start, text);
    match position.line == end.line {
        true => TextPosition {
            line: new_end.line,
            column: new_end.column + position.column - end.column,
        },
        false => TextPosition {
            line: position.line + new_end.line - end.line,
            column: position.column,
        },
    }
}

/// Место после вставки текста `text` в место `position`.
pub fn position_after_text(position: TextPosition, text: &str) -> TextPosition {
    match text.rsplit_once('\n') {
        Some((head, tail)) => TextPosition {
            line: position.line + head.matches('\n').count() + 1,
            column: tail.chars().count(),
        },
        None => TextPosition {
            line: position.line,
            column: position.column + text.chars().count(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_before_the_word_move_it_and_edits_after_do_not() {
        let at = |line, column| TextPosition { line, column };
        let edit = |start, end, text: &str| (start, end, text.to_owned());
        let word = at(5, 8);
        // Импорт строкой выше: слово уходит на строку ниже.
        assert_eq!(
            position_after_replacement(word, &edit(at(2, 0), at(2, 0), "use A;\n")),
            at(6, 8)
        );
        // Удалены две строки выше.
        assert_eq!(
            position_after_replacement(word, &edit(at(1, 0), at(3, 0), "")),
            at(3, 8)
        );
        // Вставка в той же строке перед словом.
        assert_eq!(
            position_after_replacement(word, &edit(at(5, 0), at(5, 2), "abcd")),
            at(5, 10)
        );
        // Вставка прямо перед словом.
        assert_eq!(
            position_after_replacement(word, &edit(at(5, 8), at(5, 8), "$")),
            at(5, 9)
        );
        // Правка после слова.
        assert_eq!(
            position_after_replacement(word, &edit(at(5, 9), at(5, 9), "()")),
            word
        );
        assert_eq!(
            position_after_replacement(word, &edit(at(7, 0), at(7, 0), "x\n")),
            word
        );
    }

    #[test]
    fn word_end_takes_the_rest_of_the_word() {
        assert_eq!(word_end("$this->rev", 10), 10);
        assert_eq!(word_end("$this->revoked();", 10), 14);
        assert_eq!(word_end("строка", 2), 6);
    }
}
