//! Набранное у курсора: начало слова, повод открыть список, сужение вариантов, вид и сводка.

use lsp_types::CompletionItemKind;
use pepe_core::{Snapshot, TextPosition, is_word};

use super::Candidate;
use crate::text::{CountNoun, Phrase};

/// Буква вида варианта, вид подсветки её цвета и что он для сводки.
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
    for counted in items.iter().map(|item| kind_of(item).2) {
        match counts.iter_mut().find(|(known, _)| *known == counted) {
            Some((_, count)) => *count += 1,
            None => counts.push((counted, 1)),
        }
    }
    let parts: Vec<String> = (counts.into_iter())
        .map(|(counted, count)| Phrase::Count(counted, count).to_string())
        .collect();

    parts.join(" · ")
}

/// Строка до курсора `position` текста `text`, колонка начала набираемого слова и набранное
/// начало слова.
pub fn typing(text: &Snapshot, position: TextPosition) -> (String, usize, String) {
    let before: String = text
        .line(position.line)
        .chars()
        .take(position.column)
        .collect();
    let start = position.column - word_before(&before);
    let prefix = before.chars().skip(start).collect();

    (before, start, prefix)
}

/// Оставляет варианты, подходящие к набранному `prefix`, кроме уже набранного целиком
/// и фраз: фразы ищутся заново.
pub fn narrow(items: &mut Vec<Candidate>, prefix: &str) {
    items.retain(|item| {
        !item.phrase
            && matches(&item.filter, prefix)
            && item.filter.trim_start_matches('$') != prefix
    });
}

/// Длина в символах слова, которое стоит перед курсором (текст строки до него - `before`).
pub fn word_before(before: &str) -> usize {
    before
        .chars()
        .rev()
        .take_while(|&sign| is_word(sign))
        .count()
}

/// Открывает ли набранный текст `typed` обращение к члену: `->`, `::`, а при `dot` и точка
/// после имени или скобки.
pub fn trigger(before: &str, typed: &str, dot: bool) -> bool {
    let name = |sign: char| sign.is_alphabetic() || sign == '_' || sign == ')';
    let member = before.ends_with("->") || before.ends_with("::");
    let dotted = dot
        && before
            .strip_suffix('.')
            .is_some_and(|head| head.ends_with(name));

    !typed.contains(|sign: char| sign.is_alphanumeric()) && (member || dotted)
}

/// Подходит ли вариант к набранному (общий нечёткий поиск), если совпадение начинается
/// с первой буквы варианта.
pub fn matches(filter: &str, prefix: &str) -> bool {
    let filter = filter.trim_start_matches('$');

    crate::search::fuzzy::find(prefix, filter)
        .is_some_and(|found| found.marks.first().is_none_or(|&(from, _)| from == 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::completion::words::PHRASE;

    #[test]
    fn typed_letters_match_in_order_from_the_first() {
        assert!(matches("public", "pub"));
        assert!(matches("CollectionsService", "colser"));
        assert!(!matches("ReturnTag", "tag"));
        assert!(matches("anything", ""));
    }

    #[test]
    fn open_list_narrows_by_the_typed_word() {
        let mut found = words_of(&["getAccount", "getAccountId", "setName", "get"]);
        narrow(&mut found, "getAcc");
        let labels: Vec<&str> = found.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["getAccount", "getAccountId"]);
        narrow(&mut found, "getAccount");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].label, "getAccountId");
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
        items[1].hint = PHRASE.into();
        narrow(&mut items, "fo");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "format");
    }

    #[test]
    fn member_access_opens_the_list() {
        assert!(trigger("$this->", ">", false));
        assert!(trigger("Foo::", ":", false));
        assert!(trigger("user.", ".", true));
        assert!(!trigger("user.", ".", false));
        assert!(!trigger("1.", ".", true));
        assert!(!trigger("$a -", "-", false));
    }
}
