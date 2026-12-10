//! Хлебные крошки под редактором: путь к месту курсора по структуре файла (`Класс > метод`) из
//! ответа сервера на `textDocument/documentSymbol`; спрашивается в фоне с текстом файла,
//! щелчок по части ведёт к её началу. Сервер без `documentSymbol` - крошек нет.

use std::{path::PathBuf, sync::Arc};

use pepe_core::{Buffer, Cursor};
use serde_json::Value;

use crate::app::App;

/// Часть структуры файла: имя и место от начала до конца (в символах).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Symbol {
    pub(crate) name: String,
    pub(crate) start: Cursor,
    pub(crate) end: Cursor,
}

/// Структура файла из ответа `result` о тексте `buffer`: дерево `DocumentSymbol` или список
/// `SymbolInformation` - плоским списком; позиции UTF-16 переводятся в символы.
pub(crate) fn symbols(result: &Value, buffer: &Buffer) -> Vec<Symbol> {
    let mut found = Vec::new();
    if let Some(list) = result.as_array() {
        list.iter()
            .for_each(|value| collect(value, buffer, &mut found));
    }

    found
}

fn collect(value: &Value, buffer: &Buffer, found: &mut Vec<Symbol>) {
    let range = value
        .get("range")
        .or_else(|| value.pointer("/location/range"));
    let place = |name: &str| {
        let at = range?.get(name)?;
        let number = |key: &str| Some(at.get(key)?.as_u64()? as usize);

        Some(crate::lsp::cursor(
            buffer,
            number("line")?,
            number("character")?,
        ))
    };
    let name = value.get("name").and_then(Value::as_str);
    if let (Some(name), Some(start), Some(end)) = (name, place("start"), place("end")) {
        found.push(Symbol {
            name: name.to_owned(),
            start,
            end,
        });
    }
    if let Some(children) = value.get("children").and_then(Value::as_array) {
        children
            .iter()
            .for_each(|child| collect(child, buffer, found));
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

impl App {
    /// Ответ сервера о структуре файла `file` с номером текста `revision`; ответ о тексте,
    /// который с тех пор правили, отбрасывается: о новом спросят после паузы набора.
    pub(crate) fn answered_symbols(&mut self, file: PathBuf, revision: u64, result: &Value) {
        let Some(index) = self.tabs.index_of(&file) else {
            return;
        };
        let buffer = self.tabs[index].buffer();
        if buffer.revision() != revision {
            return;
        }
        let found = symbols(result, buffer);
        self.lang.symbols.insert(file, (revision, Arc::new(found)));
        self.redraw();
    }

    /// У вкладки `index` хлебные крошки: текст, а готовый сервер его языка отдаёт структуру.
    pub(crate) fn has_crumbs(&self, index: usize) -> bool {
        let Some(editor) = self.tabs.get(index) else {
            return false;
        };
        let language = self.language(index);

        editor.buffer().is_supported()
            && language.is_some_and(|language| self.lsp.provides_symbols(language))
    }

    /// Крошки вкладки `index`: имена частей у её курсора от внешней; `None` - крошек нет.
    pub(crate) fn crumbs(&self, index: usize) -> Option<Vec<String>> {
        if !self.has_crumbs(index) {
            return None;
        }
        let editor = &self.tabs[index];
        let known = self.lang.symbols.get(editor.buffer().path());
        let names = known.map_or_else(Vec::new, |(_, symbols)| {
            (path(symbols, editor.cursor()).into_iter())
                .map(|symbol| symbol.name.clone())
                .collect()
        });

        Some(names)
    }

    /// Щелчок по части `part` крошек показанной вкладки: курсор - в её начало.
    pub(crate) fn crumb_clicked(&mut self, part: usize) {
        let Some(editor) = self.tabs.shown() else {
            return;
        };
        let start = (self.lang.symbols.get(editor.buffer().path()))
            .and_then(|(_, symbols)| Some(path(symbols, editor.cursor()).get(part)?.start));
        if let Some(start) = start {
            self.reach(start, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn range(from: (usize, usize), to: (usize, usize)) -> Value {
        json!({"start": {"line": from.0, "character": from.1},
               "end": {"line": to.0, "character": to.1}})
    }

    #[test]
    fn path_runs_from_the_outer_part_to_the_inner_in_both_answer_shapes() {
        let (_dir, buffer) = {
            let dir = crate::infra::util::TempDir::new("crumbs");
            let path = dir.join("a.php");
            std::fs::write(&path, "<?php\nclass A {\n  function 😀б() {\n  }\n}\n").unwrap();
            let buffer = Buffer::open(&path).unwrap();

            (dir, buffer)
        };
        let tree = json!([{"name": "A", "range": range((1, 0), (4, 1)), "children": [
            {"name": "😀б", "range": range((2, 11), (3, 3))}]}]);
        let flat = json!([
            {"name": "😀б", "location": {"uri": "file:///a.php", "range": range((2, 11), (3, 3))}},
            {"name": "A", "location": {"uri": "file:///a.php", "range": range((1, 0), (4, 1))}},
        ]);
        for answer in [tree, flat] {
            let symbols = symbols(&answer, &buffer);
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
        assert!(symbols(&Value::Null, &buffer).is_empty());
    }
}
