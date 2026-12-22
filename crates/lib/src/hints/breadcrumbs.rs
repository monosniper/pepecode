//! Хлебные крошки: путь к курсору по структуре файла, которую сервер отдаёт в ответе на
//! `textDocument/documentSymbol`.

use lsp_types::{DocumentSymbol, DocumentSymbolResponse, Range};
use pepe_core::{Snapshot, TextPosition};

/// Часть структуры файла (класс, метод, функция): имя, начало и конец в символах.
#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    pub name: String,
    pub start: TextPosition,
    pub end: TextPosition,
}

/// Читает структуру файла `text` из ответа `result` плоским списком. Сервер присылает дерево
/// `DocumentSymbol` или список `SymbolInformation`; позиции UTF-16 переводятся в символы.
pub fn symbols(result: Option<DocumentSymbolResponse>, text: &Snapshot) -> Vec<Symbol> {
    let mut symbols = Vec::new();
    match result {
        Some(DocumentSymbolResponse::Nested(tree)) => {
            (tree.iter()).for_each(|symbol| collect(symbol, text, &mut symbols));
        }
        Some(DocumentSymbolResponse::Flat(list)) => {
            let parts = list.into_iter();
            symbols.extend(parts.map(|it| symbol(it.name, it.location.range, text)));
        }
        None => {}
    }

    symbols
}

fn collect(node: &DocumentSymbol, text: &Snapshot, symbols: &mut Vec<Symbol>) {
    symbols.push(symbol(node.name.clone(), node.range, text));
    (node.children.iter().flatten()).for_each(|child| collect(child, text, symbols));
}

/// Часть с именем `name`, занимающая в тексте `text` диапазон `range` в единицах UTF-16.
fn symbol(name: String, range: Range, text: &Snapshot) -> Symbol {
    let text_position = |position: lsp_types::Position| {
        let line = position.line as usize;
        let utf16_column = position.character as usize;
        let column = match line < text.line_count() {
            true => crate::lsp::column(&text.line(line), utf16_column),
            false => utf16_column,
        };

        TextPosition { line, column }
    };

    Symbol {
        name,
        start: text_position(range.start),
        end: text_position(range.end),
    }
}

/// Части структуры, внутри которых лежит `position`, от внешней к внутренней.
pub fn enclosing_symbols(symbols: &[Symbol], position: TextPosition) -> Vec<&Symbol> {
    let mut enclosing: Vec<&Symbol> = (symbols.iter())
        .filter(|symbol| symbol.start <= position && position <= symbol.end)
        .collect();
    enclosing.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));

    enclosing
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn range(start: (usize, usize), end: (usize, usize)) -> Value {
        json!({"start": {"line": start.0, "character": start.1},
               "end": {"line": end.0, "character": end.1}})
    }

    fn read(answer: Value, buffer: &pepe_core::Buffer) -> Vec<Symbol> {
        let parsed = crate::lsp::parse::<lsp_types::request::DocumentSymbolRequest>(answer);

        symbols(parsed.flatten(), &buffer.snapshot())
    }

    /// Образцы ответа из спецификации: дерево `DocumentSymbol[]` и плоский
    /// `SymbolInformation[]`.
    #[test]
    fn path_runs_from_the_outer_part_to_the_inner_in_both_answer_shapes() {
        let (_dir, buffer) = {
            let dir = crate::infra::util::TempDir::new("crumbs");
            let path = dir.join("a.php");
            std::fs::write(&path, "<?php\nclass A {\n  function 😀б() {\n  }\n}\n").unwrap();
            let buffer = pepe_core::Buffer::open(&path).unwrap();

            (dir, buffer)
        };
        let (class, method) = (range((1, 0), (4, 1)), range((2, 11), (3, 3)));
        let tree = json!([{"name": "A", "kind": 5, "range": class, "selectionRange": class,
            "children": [{"name": "😀б", "detail": "()", "kind": 6, "range": method,
                "selectionRange": method}]}]);
        let flat = json!([
            {"name": "😀б", "kind": 6, "containerName": "A",
             "location": {"uri": "file:///a.php", "range": method}},
            {"name": "A", "kind": 5, "location": {"uri": "file:///a.php", "range": class}},
        ]);
        for answer in [tree, flat] {
            let symbols = read(answer, &buffer);
            let names = |position: TextPosition| -> Vec<String> {
                (enclosing_symbols(&symbols, position).into_iter())
                    .map(|symbol| symbol.name.clone())
                    .collect()
            };
            assert_eq!(
                names(TextPosition {
                    line: 2,
                    column: 12
                }),
                ["A", "😀б"]
            );
            assert_eq!(names(TextPosition { line: 1, column: 3 }), ["A"]);
            assert!(names(TextPosition { line: 0, column: 0 }).is_empty());
            // Позиции UTF-16 переведены в символы: эмодзи занимает две единицы, но это один символ.
            let inner = symbols.iter().find(|symbol| symbol.name == "😀б").unwrap();
            assert_eq!(
                inner.start,
                TextPosition {
                    line: 2,
                    column: 11
                }
            );
        }
        assert!(read(Value::Null, &buffer).is_empty());
        assert!(read(json!([]), &buffer).is_empty());
    }
}
