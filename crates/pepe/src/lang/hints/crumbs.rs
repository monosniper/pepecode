//! Хлебные крошки под редактором: путь к месту курсора по структуре файла (`Класс > метод`) из
//! ответа сервера на `textDocument/documentSymbol`; спрашивается в фоне с текстом файла,
//! щелчок по части ведёт к её началу. Сервер без `documentSymbol` - крошек нет.

use std::{path::PathBuf, sync::Arc};

use lsp_types::{DocumentSymbol, DocumentSymbolResponse, Range};
use pepe_core::{Buffer, Cursor};

/// Часть структуры файла: имя и место от начала до конца (в символах).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Symbol {
    pub(crate) name: String,
    pub(crate) start: Cursor,
    pub(crate) end: Cursor,
}

/// Структура файла из ответа `result` о тексте `buffer`: дерево `DocumentSymbol` или список
/// `SymbolInformation` - плоским списком; позиции UTF-16 переводятся в символы.
pub(crate) fn symbols(result: Option<DocumentSymbolResponse>, buffer: &Buffer) -> Vec<Symbol> {
    let mut found = Vec::new();
    match result {
        Some(DocumentSymbolResponse::Nested(tree)) => {
            (tree.iter()).for_each(|symbol| collect(symbol, buffer, &mut found));
        }
        Some(DocumentSymbolResponse::Flat(list)) => {
            let parts = list.into_iter();
            found.extend(parts.map(|it| symbol(it.name, it.location.range, buffer)));
        }
        None => {}
    }

    found
}

pub(crate) fn collect(value: &DocumentSymbol, buffer: &Buffer, found: &mut Vec<Symbol>) {
    found.push(symbol(value.name.clone(), value.range, buffer));
    (value.children.iter().flatten()).for_each(|child| collect(child, buffer, found));
}

/// Часть с именем `name` и местом `range` в единицах UTF-16 текста `buffer`.
pub(crate) fn symbol(name: String, range: Range, buffer: &Buffer) -> Symbol {
    let place = |at: lsp_types::Position| {
        crate::lsp::cursor(buffer, at.line as usize, at.character as usize)
    };

    Symbol {
        name,
        start: place(range.start),
        end: place(range.end),
    }
}

/// Части структуры, в которых стоит `cursor`, от внешней к внутренней.
pub(crate) fn path(symbols: &[Symbol], cursor: Cursor) -> Vec<&Symbol> {
    let mut path: Vec<&Symbol> = (symbols.iter())
        .filter(|symbol| symbol.start <= cursor && cursor <= symbol.end)
        .collect();
    path.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));

    path
}

/// Структура файлов от серверов: номер текста, о котором ответ, и части.
pub(crate) type FileSymbols = (u64, Arc<Vec<Symbol>>);

impl crate::lang::hints::Hints {
    /// Структура файла `file` от сервера.
    pub(crate) fn outline(&mut self, file: PathBuf, symbols: FileSymbols) {
        self.symbols.insert(file, symbols);
    }

    /// Структура файла `path`, если сервер её прислал.
    pub(crate) fn symbols(&self, path: &std::path::Path) -> Option<&FileSymbols> {
        self.symbols.get(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn range(from: (usize, usize), to: (usize, usize)) -> Value {
        json!({"start": {"line": from.0, "character": from.1},
               "end": {"line": to.0, "character": to.1}})
    }

    fn read(answer: Value, buffer: &Buffer) -> Vec<Symbol> {
        let parsed = crate::lsp::parse::<lsp_types::request::DocumentSymbolRequest>(answer);

        symbols(parsed.flatten(), buffer)
    }

    /// Образцы ответа из спецификации: дерево `DocumentSymbol[]` и плоский
    /// `SymbolInformation[]`.
    #[test]
    fn path_runs_from_the_outer_part_to_the_inner_in_both_answer_shapes() {
        let (_dir, buffer) = {
            let dir = crate::infra::util::TempDir::new("crumbs");
            let path = dir.join("a.php");
            std::fs::write(&path, "<?php\nclass A {\n  function 😀б() {\n  }\n}\n").unwrap();
            let buffer = Buffer::open(&path).unwrap();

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
            let names = |at: Cursor| -> Vec<String> {
                (path(&symbols, at).into_iter())
                    .map(|symbol| symbol.name.clone())
                    .collect()
            };
            assert_eq!(
                names(Cursor {
                    line: 2,
                    column: 12
                }),
                ["A", "😀б"]
            );
            assert_eq!(names(Cursor { line: 1, column: 3 }), ["A"]);
            assert!(names(Cursor { line: 0, column: 0 }).is_empty());
            // Позиции UTF-16 переведены в символы: эмодзи - две единицы, один символ.
            let inner = symbols.iter().find(|symbol| symbol.name == "😀б").unwrap();
            assert_eq!(
                inner.start,
                Cursor {
                    line: 2,
                    column: 11
                }
            );
        }
        assert!(read(Value::Null, &buffer).is_empty());
        assert!(read(json!([]), &buffer).is_empty());
    }
}
