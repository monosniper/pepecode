//! Хлебные крошки: путь к месту курсора по структуре файла из ответа на
//! `textDocument/documentSymbol`.

use lsp_types::{DocumentSymbol, DocumentSymbolResponse, Range};
use pepe_core::{Snapshot, TextPosition};

/// Часть структуры файла: имя и место от начала до конца (в символах).
#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    pub name: String,
    pub start: TextPosition,
    pub end: TextPosition,
}

/// Структура файла из ответа `result` о тексте `text`: дерево `DocumentSymbol` или список
/// `SymbolInformation` - плоским списком; позиции UTF-16 переводятся в символы.
pub fn symbols(result: Option<DocumentSymbolResponse>, text: &Snapshot) -> Vec<Symbol> {
    let mut found = Vec::new();
    match result {
        Some(DocumentSymbolResponse::Nested(tree)) => {
            (tree.iter()).for_each(|symbol| collect(symbol, text, &mut found));
        }
        Some(DocumentSymbolResponse::Flat(list)) => {
            let parts = list.into_iter();
            found.extend(parts.map(|it| symbol(it.name, it.location.range, text)));
        }
        None => {}
    }

    found
}

fn collect(value: &DocumentSymbol, text: &Snapshot, found: &mut Vec<Symbol>) {
    found.push(symbol(value.name.clone(), value.range, text));
    (value.children.iter().flatten()).for_each(|child| collect(child, text, found));
}

/// Часть с именем `name` и местом `range` в единицах UTF-16 текста `text`.
fn symbol(name: String, range: Range, text: &Snapshot) -> Symbol {
    let place = |at: lsp_types::Position| {
        let line = at.line as usize;
        let units = at.character as usize;
        let column = match line < text.line_count() {
            true => crate::lsp::column(&text.line(line), units),
            false => units,
        };

        TextPosition { line, column }
    };

    Symbol {
        name,
        start: place(range.start),
        end: place(range.end),
    }
}

/// Части структуры, в которых стоит `position`, от внешней к внутренней.
pub fn enclosing_symbols(symbols: &[Symbol], position: TextPosition) -> Vec<&Symbol> {
    let mut path: Vec<&Symbol> = (symbols.iter())
        .filter(|symbol| symbol.start <= position && position <= symbol.end)
        .collect();
    path.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));

    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn range(from: (usize, usize), to: (usize, usize)) -> Value {
        json!({"start": {"line": from.0, "character": from.1},
               "end": {"line": to.0, "character": to.1}})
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
            let names = |at: TextPosition| -> Vec<String> {
                (enclosing_symbols(&symbols, at).into_iter())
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
            // Позиции UTF-16 переведены в символы: эмодзи - две единицы, один символ.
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
