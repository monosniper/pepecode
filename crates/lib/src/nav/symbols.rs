//! Символы проекта из ответа сервера на `workspace/symbol`: порядок по набранному, значок вида и
//! место имени в файле.

use std::{cmp::Reverse, path::PathBuf};

use lsp_types::{OneOf, SymbolKind, WorkspaceSymbolResponse};
use pepe_core::{TextPosition, is_word};
use pepe_ui::draw::Icon;

use crate::{
    lang::syntax::HighlightKind,
    lsp::{self, utf16_position},
    search::fuzzy::FuzzyQuery,
};

/// Наибольшее число символов в списке.
pub const MAX_SYMBOLS: usize = 200;

/// Символ проекта, который нашёл сервер.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectSymbol {
    pub name: String,
    pub kind: SymbolKind,
    /// Класс, модуль или пространство имён, где он объявлен; пусто - сервер не назвал.
    pub container: String,
    pub path: PathBuf,
    /// Начало и конец символа или его имени, столбцы в единицах UTF-16; `None` - сервер назвал
    /// только файл.
    pub range: Option<(TextPosition, TextPosition)>,
    /// Номера символов имени, совпавших с набранным.
    pub letters: Vec<usize>,
    /// Насколько имя подходит к набранному; `None` - сервер нашёл символ не по имени.
    pub score: Option<i32>,
}

/// Символы из ответа `response` на набранное `typed_text`, лучшие первыми, не больше `MAX_SYMBOLS`.
/// Символы не в файлах этой машины пропускаются.
pub fn symbol_matches(
    response: Option<WorkspaceSymbolResponse>,
    typed_text: &str,
) -> Vec<ProjectSymbol> {
    let query = FuzzyQuery::new(typed_text);
    let symbol = |name: String, kind, container: Option<String>, uri: &str, range| {
        let fuzzy_match = query.find(&name);

        Some(ProjectSymbol {
            path: lsp::path(uri)?,
            name,
            kind,
            container: container.unwrap_or_default(),
            range,
            letters: fuzzy_match
                .as_ref()
                .map_or_else(Vec::new, |fuzzy_match| fuzzy_match.letters()),
            score: fuzzy_match.map(|fuzzy_match| fuzzy_match.score),
        })
    };
    let range_of =
        |range: lsp_types::Range| (utf16_position(range.start), utf16_position(range.end));
    let symbols = match response {
        None => Vec::new(),
        Some(WorkspaceSymbolResponse::Flat(list)) => (list.into_iter())
            .filter_map(|it| {
                let range = Some(range_of(it.location.range));

                symbol(
                    it.name,
                    it.kind,
                    it.container_name,
                    it.location.uri.as_str(),
                    range,
                )
            })
            .collect(),
        Some(WorkspaceSymbolResponse::Nested(list)) => (list.into_iter())
            .filter_map(|it| {
                let (uri, range) = match it.location {
                    OneOf::Left(location) => (location.uri, Some(range_of(location.range))),
                    OneOf::Right(file) => (file.uri, None),
                };

                symbol(it.name, it.kind, it.container_name, uri.as_str(), range)
            })
            .collect(),
    };

    best_symbols(symbols)
}

/// Символы, лучшие первыми, не больше `MAX_SYMBOLS`. При равных очках порядок прежний, а найденные
/// не по имени стоят последними.
pub fn best_symbols(mut symbols: Vec<ProjectSymbol>) -> Vec<ProjectSymbol> {
    symbols.sort_by_key(|symbol| Reverse(symbol.score));
    symbols.truncate(MAX_SYMBOLS);

    symbols
}

/// Место имени `name` в символе, который занимает `range`; столбцы - в единицах UTF-16. Строку
/// файла по номеру даёт `line_at`. Если имени там нет, это начало символа.
pub fn name_position(
    name: &str,
    (start, end): (TextPosition, TextPosition),
    line_at: impl Fn(usize) -> Option<String>,
) -> TextPosition {
    // К имени функции сервер может приписать параметры.
    let name = name.split('(').next().unwrap_or(name);
    if name.is_empty() {
        return start;
    }
    for line in start.line..=end.line {
        let Some(text) = line_at(line) else {
            break;
        };
        let first_char = match line == start.line {
            true => lsp::column(&text, start.column),
            false => 0,
        };
        let last_char = match line == end.line {
            true => lsp::column(&text, end.column),
            false => usize::MAX,
        };
        let in_symbol = |&(char_index, _): &(usize, usize)| {
            char_index >= first_char && char_index + name.chars().count() <= last_char
        };
        let mut occurrences = (text.match_indices(name))
            .filter(|&(byte, _)| is_whole_word(&text, byte, name))
            .map(|(byte, _)| (text[..byte].chars().count(), byte));
        if let Some((_, byte)) = occurrences.find(in_symbol) {
            return TextPosition {
                line,
                column: text[..byte].encode_utf16().count(),
            };
        }
    }

    start
}

/// Не продолжается ли слово за краями `name`, которое стоит в `text` с байта `byte`.
fn is_whole_word(text: &str, byte: usize, name: &str) -> bool {
    let continues = |inside: Option<char>, outside: Option<char>| {
        inside.is_some_and(is_word) && outside.is_some_and(is_word)
    };
    let (text_before, text_after) = (&text[..byte], &text[byte + name.len()..]);

    !continues(name.chars().next(), text_before.chars().next_back())
        && !continues(name.chars().next_back(), text_after.chars().next())
}

/// Занимает ли `range` ровно имя `name`: тогда его начало - место имени.
pub fn is_name_range(name: &str, (start, end): (TextPosition, TextPosition)) -> bool {
    start.line == end.line && end.column.checked_sub(start.column) == Some(utf16_len(name))
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Значок вида символа и класс подсветки, цветом которого он рисуется; без класса он приглушён.
pub fn symbol_icon(kind: SymbolKind) -> (Icon, Option<HighlightKind>) {
    match kind {
        SymbolKind::METHOD | SymbolKind::FUNCTION | SymbolKind::CONSTRUCTOR => {
            (Icon::SymbolMethod, Some(HighlightKind::Function))
        }
        SymbolKind::CLASS | SymbolKind::STRUCT | SymbolKind::OBJECT => {
            (Icon::Class, Some(HighlightKind::Type))
        }
        SymbolKind::INTERFACE => (Icon::SymbolInterface, Some(HighlightKind::Type)),
        SymbolKind::ENUM => (Icon::SymbolEnum, Some(HighlightKind::Type)),
        SymbolKind::TYPE_PARAMETER => (Icon::Type, Some(HighlightKind::Type)),
        SymbolKind::FIELD | SymbolKind::PROPERTY | SymbolKind::KEY => {
            (Icon::SymbolProperty, Some(HighlightKind::Property))
        }
        SymbolKind::CONSTANT | SymbolKind::ENUM_MEMBER => {
            (Icon::SymbolConstant, Some(HighlightKind::Constant))
        }
        SymbolKind::MODULE | SymbolKind::NAMESPACE | SymbolKind::PACKAGE => {
            (Icon::SymbolNamespace, None)
        }
        SymbolKind::VARIABLE => (Icon::SymbolVariable, None),
        _ => (Icon::Code, None),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn at(line: usize, column: usize) -> TextPosition {
        TextPosition { line, column }
    }

    fn read(answer: Value, typed_text: &str) -> Vec<ProjectSymbol> {
        let parsed = lsp::parse::<lsp_types::request::WorkspaceSymbolRequest>(answer);

        symbol_matches(parsed.flatten(), typed_text)
    }

    fn range() -> Value {
        json!({"start": {"line": 3, "character": 7}, "end": {"line": 3, "character": 10}})
    }

    /// Образцы ответа из спецификации: `SymbolInformation[]`, `WorkspaceSymbol[]`, где у места
    /// может не быть диапазона, и `null`.
    #[test]
    fn symbols_are_read_in_both_answer_shapes() {
        let flat_answer = json!([{"name": "Run", "kind": 6, "containerName": "A",
            "location": {"uri": "file:///p/a.rs", "range": range()}}]);
        let [symbol] = &read(flat_answer, "run")[..] else {
            panic!("символ один");
        };
        assert_eq!((&*symbol.name, &*symbol.container), ("Run", "A"));
        assert_eq!(symbol.path, PathBuf::from("/p/a.rs"));
        assert_eq!(symbol.range, Some((at(3, 7), at(3, 10))));
        assert_eq!(symbol.letters, [0, 1, 2]);
        let nested = json!([
            {"name": "b", "kind": 12, "location": {"uri": "file:///p/b.rs"}},
            {"name": "c", "kind": 12, "location": {"uri": "file:///p/c.rs", "range": range()}},
            {"name": "d", "kind": 12, "location": {"uri": "jar:///p/d.rs"}},
        ]);
        let symbols = read(nested, "");
        let ranges: Vec<_> = symbols.iter().map(|it| (&*it.name, it.range)).collect();
        assert_eq!(ranges, [("b", None), ("c", Some((at(3, 7), at(3, 10))))]);
        assert!(read(Value::Null, "x").is_empty());
    }

    #[test]
    fn better_names_come_first_and_found_by_other_means_last() {
        let symbol = |name: &str| {
            json!({"name": name, "kind": 12,
                "location": {"uri": "file:///p/a.rs", "range": range()}})
        };
        let answer = json!([
            symbol("other"),
            symbol("do_run"),
            symbol("run"),
            symbol("runner")
        ]);
        let symbols = read(answer, "run");
        let names: Vec<_> = symbols.iter().map(|it| &*it.name).collect();
        assert_eq!(names, ["run", "runner", "do_run", "other"]);
        assert_eq!((symbols[3].score, symbols[3].letters.len()), (None, 0));
        let many: Vec<_> = (0..MAX_SYMBOLS + 5).map(|_| symbol("run")).collect();
        assert_eq!(read(json!(many), "run").len(), MAX_SYMBOLS);
    }

    #[test]
    fn name_is_found_inside_the_symbol() {
        let lines = ["fn b() {} /* 😀 */ struct bb; fn b(x: b) {", "  bb", "}"];
        let line_at = |line: usize| lines.get(line).map(|line| (*line).to_owned());
        let find = |name, start, end| name_position(name, (start, end), line_at);
        assert_eq!(find("b", at(0, 0), at(0, 9)), at(0, 3));
        // Столбцы в единицах UTF-16: эмодзи занимает две.
        assert_eq!(find("b", at(0, 19), at(2, 1)), at(0, 33));
        assert_eq!(find("b(x)", at(0, 19), at(2, 1)), at(0, 33));
        assert_eq!(find("bb", at(0, 30), at(2, 1)), at(1, 2));
        // Имени нет в символе, пустое имя, строки нет в файле: начало символа.
        assert_eq!(find("c", at(0, 19), at(2, 1)), at(0, 19));
        assert_eq!(find("b", at(0, 0), at(0, 3)), at(0, 0));
        assert_eq!(find("", at(0, 5), at(2, 1)), at(0, 5));
        assert_eq!(find("b", at(7, 5), at(9, 1)), at(7, 5));
    }

    #[test]
    fn range_of_the_name_is_told_from_the_range_of_the_symbol() {
        assert!(is_name_range("a😀", (at(1, 4), at(1, 7))));
        assert!(!is_name_range("a😀", (at(1, 4), at(1, 6))));
        assert!(!is_name_range("abc", (at(1, 4), at(2, 7))));
        assert!(!is_name_range("abc", (at(1, 4), at(1, 1))));
    }

    #[test]
    fn kinds_have_their_icons() {
        let function = Some(HighlightKind::Function);
        assert_eq!(
            symbol_icon(SymbolKind::CONSTRUCTOR),
            (Icon::SymbolMethod, function)
        );
        assert_eq!(symbol_icon(SymbolKind::STRUCT).0, Icon::Class);
        assert_eq!(symbol_icon(SymbolKind::INTERFACE).0, Icon::SymbolInterface);
        assert_eq!(symbol_icon(SymbolKind::ENUM).0, Icon::SymbolEnum);
        assert_eq!(symbol_icon(SymbolKind::TYPE_PARAMETER).0, Icon::Type);
        assert_eq!(symbol_icon(SymbolKind::FIELD).0, Icon::SymbolProperty);
        assert_eq!(symbol_icon(SymbolKind::ENUM_MEMBER).0, Icon::SymbolConstant);
        assert_eq!(
            symbol_icon(SymbolKind::MODULE),
            (Icon::SymbolNamespace, None)
        );
        assert_eq!(
            symbol_icon(SymbolKind::VARIABLE),
            (Icon::SymbolVariable, None)
        );
        assert_eq!(symbol_icon(SymbolKind::EVENT), (Icon::Code, None));
    }
}
