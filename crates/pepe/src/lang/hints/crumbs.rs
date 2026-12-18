//! Хлебные крошки под редактором: путь к месту курсора по структуре файла (`Класс > метод`) из
//! ответа сервера на `textDocument/documentSymbol`; спрашивается на каждый новый текст, щелчок по
//! части ведёт к её началу. Сервер без `documentSymbol` - крошек нет.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use lsp_types::{DocumentSymbol, DocumentSymbolResponse, Range};
use pepe_core::{Cursor, Snapshot};

use crate::app::Fx;
use crate::editor::texts::msg::TextsMsg;
use crate::lang::hints::{Asked, Hints};
use crate::lang::nav::msg::NavMsg;
use crate::lsp::msg::Kind;
use pepe_lib::nav::hierarchy::Type;

/// Часть структуры файла: имя и место от начала до конца (в символах).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Symbol {
    pub(crate) name: String,
    pub(crate) start: Cursor,
    pub(crate) end: Cursor,
}

/// Структура файла из ответа `result` о тексте `text`: дерево `DocumentSymbol` или список
/// `SymbolInformation` - плоским списком; позиции UTF-16 переводятся в символы.
pub(crate) fn symbols(result: Option<DocumentSymbolResponse>, text: &Snapshot) -> Vec<Symbol> {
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
            true => pepe_lib::lsp::column(&text.line(line), units),
            false => units,
        };

        Cursor { line, column }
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

impl Hints {
    /// Структура файла `path`, если сервер её прислал.
    pub(crate) fn symbols(&self, path: &Path) -> Option<&FileSymbols> {
        self.symbols.get(path)
    }

    /// Текст `path` открыт или сменился (C11 шаг 16а): вопрос серверам о его структуре, если
    /// прежний о нём не ждёт ответа (`Servers` спросит о тексте, который знает к отправке).
    pub(super) fn ask_symbols(&mut self, path: &Path, fx: &mut Fx<Self>) {
        let waits = (self.asked.asks()).any(|asked| *asked == Asked::Symbols(path.to_owned()));
        if !waits {
            self.ask_about(
                path,
                (Kind::Symbols, Cursor { line: 0, column: 0 }),
                false,
                fx,
            );
        }
    }

    /// Ответ о структуре текста `revision` файла `file` (C11 шаг 25): о копии той же ревизии -
    /// крошки и типы для иерархии.
    pub(super) fn symbols_answered(
        &mut self,
        (file, revision): (PathBuf, u64),
        result: Option<DocumentSymbolResponse>,
        fx: &mut Fx<Self>,
    ) {
        let Some(held) = self
            .docs
            .get(&file)
            .filter(|held| held.doc.revision == revision)
        else {
            return;
        };
        let types = Type::all(result.as_ref());
        let found = symbols(result, &held.doc.snapshot);
        self.symbols
            .insert(file.clone(), (revision, Arc::new(found)));
        fx.redraw();
        fx.to(NavMsg::Outlined {
            file,
            revision,
            types,
        });
    }

    /// Щелчок по части `part` крошек показанного текста (C11 шаг 26): курсор - в её начало.
    pub(super) fn crumb(&mut self, part: usize, fx: &mut Fx<Self>) {
        let Some(caret) = self
            .caret
            .as_ref()
            .filter(|caret| Some(&caret.path) == self.shown.as_ref())
        else {
            return;
        };
        let Some((_, found)) = self.symbols.get(&caret.path) else {
            return;
        };
        let Some(start) = path(found, caret.caret)
            .get(part)
            .map(|symbol| symbol.start)
        else {
            return;
        };
        fx.to(TextsMsg::Select {
            path: caret.path.clone(),
            revision: caret.revision,
            from: start,
            to: None,
            center: true,
            record: true,
            row: None,
        });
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

    fn read(answer: Value, buffer: &pepe_core::Buffer) -> Vec<Symbol> {
        let parsed = pepe_lib::lsp::parse::<lsp_types::request::DocumentSymbolRequest>(answer);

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
