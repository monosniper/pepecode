//! Набранное у курсора: где начинается слово, пора ли открыть список дополнения и какие варианты
//! подходят. Здесь же буква вида варианта и сводка вариантов по видам.

use lsp_types::CompletionItemKind;
use pepe_core::{Snapshot, TextPosition, is_word};

use super::Candidate;
use crate::text::{CountNoun, Phrase};

/// Буква вида варианта, вид подсветки, который даёт ей цвет, и слово, которым вариант считается
/// в сводке.
pub fn kind_of(item: &Candidate) -> (char, Option<crate::lang::syntax::HighlightKind>, CountNoun) {
    use crate::lang::syntax::HighlightKind;
    match item.kind {
        _ if item.phrase => ('s', Some(HighlightKind::String), CountNoun::Phrases),
        Some(
            CompletionItemKind::METHOD
            | CompletionItemKind::FUNCTION
            | CompletionItemKind::CONSTRUCTOR,
        ) => ('m', Some(HighlightKind::Function), CountNoun::Methods),
        Some(CompletionItemKind::FIELD | CompletionItemKind::PROPERTY) => {
            ('p', Some(HighlightKind::Property), CountNoun::Properties)
        }
        Some(
            CompletionItemKind::CLASS
            | CompletionItemKind::INTERFACE
            | CompletionItemKind::ENUM
            | CompletionItemKind::STRUCT,
        ) => ('t', Some(HighlightKind::Type), CountNoun::Classes),
        Some(CompletionItemKind::ENUM_MEMBER | CompletionItemKind::CONSTANT) => {
            ('c', Some(HighlightKind::Constant), CountNoun::Constants)
        }
        Some(CompletionItemKind::KEYWORD) => {
            ('k', Some(HighlightKind::Keyword), CountNoun::Keywords)
        }
        Some(CompletionItemKind::VARIABLE) => ('v', None, CountNoun::Variables),
        _ => ('w', None, CountNoun::Words),
    }
}

/// Сводка вариантов по видам в порядке первого появления: "4 метода · 1 константа".
pub fn summary(items: &[Candidate]) -> String {
    let mut counts: Vec<(CountNoun, usize)> = Vec::new();
    for noun in items.iter().map(|item| kind_of(item).2) {
        match counts
            .iter_mut()
            .find(|(counted_noun, _)| *counted_noun == noun)
        {
            Some((_, count)) => *count += 1,
            None => counts.push((noun, 1)),
        }
    }
    let parts: Vec<String> = (counts.into_iter())
        .map(|(noun, count)| Phrase::Count(noun, count).to_string())
        .collect();

    parts.join(" · ")
}

/// Строка до курсора `position` текста `text`, колонка начала набираемого слова и набранное
/// начало слова.
pub fn typing(text: &Snapshot, position: TextPosition) -> (String, usize, String) {
    let line_before_caret = text.line_before(position);
    let start = position.column - word_before(&line_before_caret);
    let prefix = line_before_caret.chars().skip(start).collect();

    (line_before_caret, start, prefix)
}

/// Оставляет варианты, подходящие к набранному `prefix`, кроме фраз: фразы ищутся заново. Вариант,
/// набранный целиком, остаётся, только если он правит и другие места: добавляет подключение.
pub fn narrow(items: &mut Vec<Candidate>, prefix: &str) {
    items.retain(|item| {
        !item.phrase
            && matches(&item.filter, prefix)
            && (item.filter.trim_start_matches('$') != prefix || !item.edits.is_empty())
    });
}

/// Длина в символах слова, которое стоит перед курсором (текст строки до него -
/// `line_before_caret`).
pub fn word_before(line_before_caret: &str) -> usize {
    line_before_caret
        .chars()
        .rev()
        .take_while(|&sign| is_word(sign))
        .count()
}

/// Начал ли набранный текст `typed_text` обращение к члену: `->` или `::`, а при `allows_dot` ещё и
/// точку после значения.
pub fn is_member_access(line_before_caret: &str, typed_text: &str, allows_dot: bool) -> bool {
    let is_arrow_or_colons = line_before_caret.ends_with("->") || line_before_caret.ends_with("::");
    let is_dot_access = allows_dot
        && line_before_caret
            .strip_suffix('.')
            .is_some_and(ends_with_value);

    !typed_text.contains(|sign: char| sign.is_alphanumeric())
        && (is_arrow_or_colons || is_dot_access)
}

/// Кончается ли `text` тем, у чего бывают члены: именем, скобкой или номером поля (`pair.0`). За
/// ними бывают знаки `?` и `!`. Просто число - не значение: точка за ним - часть дроби.
fn ends_with_value(text: &str) -> bool {
    let text = text.strip_suffix(['?', '!']).unwrap_or(text);
    let word_start = text.trim_end_matches(is_word).len();
    match text[word_start..].chars().next() {
        None => text.ends_with([')', ']']),
        Some(first_sign) if first_sign.is_numeric() => {
            (text[..word_start].strip_suffix('.')).is_some_and(ends_with_value)
        }
        Some(_) => true,
    }
}

/// Подходит ли вариант к набранному: буквы набранного идут в нём по порядку, начиная с первой буквы
/// варианта. Регистр не учитывается.
pub fn matches(filter: &str, prefix: &str) -> bool {
    let filter = filter.trim_start_matches('$');

    crate::search::fuzzy::is_in_order(prefix, filter, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{lang::completion::words::PHRASE, text::t};

    #[test]
    fn typed_letters_match_in_order_from_the_first() {
        assert!(matches("public", "pub"));
        assert!(matches("CollectionsService", "colser"));
        assert!(!matches("ReturnTag", "tag"));
        // Подряд буквы стоят и дальше, но вариант подходит с первой.
        assert!(matches("setTest", "st"));
        assert!(matches("anything", ""));
    }

    #[test]
    fn open_list_narrows_by_the_typed_word() {
        let mut candidates = words_of(&["getAccount", "getAccountId", "setName", "get"]);
        narrow(&mut candidates, "getAcc");
        let labels: Vec<&str> = candidates.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["getAccount", "getAccountId"]);
        narrow(&mut candidates, "getAccount");
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].label, "getAccountId");
    }

    fn words_of(labels: &[&str]) -> Vec<Candidate> {
        (labels.iter())
            .map(|label| Candidate {
                label: label.to_string(),
                hint: String::new(),
                filter: label.to_string(),
                text: label.to_string(),
                caret: None,
                from: None,
                to: None,
                tail: 0,
                keyword: false,
                phrase: false,
                kind: None,
                edits: Vec::new(),
            })
            .collect()
    }

    #[test]
    fn narrowing_drops_phrases_by_kind_not_by_hint() {
        let mut items = words_of(&["foreach", "format"]);
        items[0].phrase = true;
        items[1].hint = t(PHRASE).into();
        narrow(&mut items, "fo");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "format");
    }

    #[test]
    fn whole_word_stays_if_it_adds_an_import() {
        let mut items = words_of(&["DateTime", "DateTimeZone"]);
        narrow(&mut items, "DateTime");
        assert_eq!(items.len(), 1);
        let mut items = words_of(&["DateTime"]);
        let start = TextPosition { line: 0, column: 0 };
        items[0].edits = vec![(start, start, "use DateTime;\n".into())];
        narrow(&mut items, "DateTime");
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn member_access_opens_the_list() {
        assert!(is_member_access("$this->", ">", false));
        assert!(is_member_access("Foo::", ":", false));
        assert!(is_member_access("user.", ".", true));
        assert!(!is_member_access("user.", ".", false));
        for value in [
            "user1", "items[0]", "f()", "pair.0", "pair.0.1", "it?", "x1!", "_",
        ] {
            let line = format!("let a = {value}.");
            assert!(is_member_access(&line, ".", true), "{line}");
        }
        for number in ["1", "10", "0x1f", "1.0", "a = ", "", "a +"] {
            let line = format!("{number}.");
            assert!(!is_member_access(&line, ".", true), "{line}");
        }
        assert!(!is_member_access("$a -", "-", false));
    }
}
