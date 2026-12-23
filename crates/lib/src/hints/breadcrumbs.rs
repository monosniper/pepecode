//! Структура файла из ответа сервера на `textDocument/documentSymbol`: по ней строятся хлебные
//! крошки, окошко символов файла и панель структуры.

use std::cmp::Reverse;

use lsp_types::{DocumentSymbol, DocumentSymbolResponse, Position, SymbolInformation, SymbolKind};
use pepe_core::{Snapshot, TextPosition};

use crate::{
    lsp::utf16_position,
    nav::symbols::{is_name_range, name_position},
    search::fuzzy::{FuzzyQuery, Match},
};

/// Часть структуры файла (класс, метод, функция): имя, вид, начало и конец, начало имени и
/// вложенность. Места - в символах.
#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub start: TextPosition,
    pub end: TextPosition,
    pub name_start: TextPosition,
    /// Во скольких частях она лежит.
    pub depth: usize,
}

/// Читает структуру файла `text` из ответа `result` по порядку, вложенные части - сразу за внешней.
/// Сервер присылает дерево `DocumentSymbol` или список `SymbolInformation`: в списке вложенность
/// видна по местам. Позиции UTF-16 переводятся в символы.
pub fn symbols(result: Option<DocumentSymbolResponse>, text: &Snapshot) -> Vec<Symbol> {
    let mut symbols = Vec::new();
    match result {
        Some(DocumentSymbolResponse::Nested(tree)) => {
            (tree.iter()).for_each(|symbol| collect(symbol, 0, text, &mut symbols));
        }
        Some(DocumentSymbolResponse::Flat(list)) => {
            symbols.extend(list.into_iter().map(|it| flat_symbol(it, text)));
            symbols.sort_by_key(|symbol| (symbol.start, Reverse(symbol.end)));
            let mut outer_ends: Vec<TextPosition> = Vec::new();
            for symbol in &mut symbols {
                while outer_ends.pop_if(|end| *end <= symbol.start).is_some() {}
                symbol.depth = outer_ends.len();
                outer_ends.push(symbol.end);
            }
        }
        None => {}
    }

    symbols
}

fn collect(node: &DocumentSymbol, depth: usize, text: &Snapshot, symbols: &mut Vec<Symbol>) {
    symbols.push(Symbol {
        name: node.name.clone(),
        kind: node.kind,
        start: text_position(node.range.start, text),
        end: text_position(node.range.end, text),
        name_start: text_position(node.selection_range.start, text),
        depth,
    });
    for child in node.children.iter().flatten() {
        collect(child, depth + 1, text, symbols);
    }
}

/// Часть из списка без вложенности. Место имени сервер в нём не называет: оно ищется в тексте.
fn flat_symbol(symbol: SymbolInformation, text: &Snapshot) -> Symbol {
    let range = symbol.location.range;
    let utf16_range = (utf16_position(range.start), utf16_position(range.end));
    let name_start = match is_name_range(&symbol.name, utf16_range) {
        true => utf16_range.0,
        false => name_position(&symbol.name, utf16_range, |line| {
            (line < text.line_count()).then(|| text.line(line))
        }),
    };
    let name_start = Position::new(name_start.line as u32, name_start.column as u32);

    Symbol {
        name: symbol.name,
        kind: symbol.kind,
        start: text_position(range.start, text),
        end: text_position(range.end, text),
        name_start: text_position(name_start, text),
        depth: 0,
    }
}

/// Место `position` в единицах UTF-16 как место текста `text` в символах.
fn text_position(position: Position, text: &Snapshot) -> TextPosition {
    let line = position.line as usize;
    let utf16_column = position.character as usize;
    let column = match line < text.line_count() {
        true => crate::lsp::column(&text.line(line), utf16_column),
        false => utf16_column,
    };

    TextPosition { line, column }
}

/// Номер самой вложенной части, внутри которой лежит `position`.
pub fn innermost_symbol(symbols: &[Symbol], position: TextPosition) -> Option<usize> {
    (symbols.iter().enumerate())
        .filter(|(_, symbol)| symbol.start <= position && position <= symbol.end)
        .max_by_key(|(_, symbol)| (symbol.start, Reverse(symbol.end)))
        .map(|(index, _)| index)
}

/// Номера частей, в которых лежит часть `index`, от ближайшей к внешней.
pub fn outer_symbols(symbols: &[Symbol], index: usize) -> impl Iterator<Item = usize> {
    let mut depth = symbols.get(index).map_or(0, |symbol| symbol.depth);

    (0..index).rev().filter(move |&outer| {
        let is_outer = symbols[outer].depth < depth;
        if is_outer {
            depth = symbols[outer].depth;
        }

        is_outer
    })
}

/// Часть структуры, подходящая под набранное: её номер и номера совпавших символов имени.
#[derive(Clone, Debug, PartialEq)]
pub struct SymbolMatch {
    pub index: usize,
    pub letters: Vec<usize>,
}

/// Части с именем, подходящим под `typed`, и все, в которых они лежат, по порядку файла; у внешних
/// `letters` пуст. Второе - номер строки, которая подходит лучше всех.
pub fn matching_symbols(symbols: &[Symbol], typed: &str) -> (Vec<SymbolMatch>, usize) {
    let query = FuzzyQuery::new(typed);
    let found: Vec<Option<Match>> = symbols.iter().map(|it| query.find(&it.name)).collect();
    let mut is_shown: Vec<bool> = found.iter().map(Option::is_some).collect();
    // Вложенные части идут за внешней: с конца видно, есть ли среди них показанные.
    let mut shown_depth = 0;
    for index in (0..symbols.len()).rev() {
        let depth = symbols[index].depth;
        is_shown[index] |= depth < shown_depth;
        if is_shown[index] {
            shown_depth = depth;
        }
    }
    let best_index = (found.iter().enumerate())
        .filter_map(|(index, it)| Some((it.as_ref()?.score, Reverse(index))))
        .max()
        .map(|(_, Reverse(index))| index);
    let matches: Vec<SymbolMatch> = (found.into_iter().enumerate())
        .filter(|(index, _)| is_shown[*index])
        .map(|(index, found)| SymbolMatch {
            index,
            letters: found.map_or_else(Vec::new, |found| found.letters()),
        })
        .collect();
    let best_row = matches.iter().position(|it| Some(it.index) == best_index);

    (matches, best_row.unwrap_or(0))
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

    fn part(name: &str, lines: (usize, usize), depth: usize) -> Symbol {
        let at = |line| TextPosition { line, column: 0 };

        Symbol {
            name: name.into(),
            kind: SymbolKind::CLASS,
            start: at(lines.0),
            end: at(lines.1),
            name_start: at(lines.0),
            depth,
        }
    }

    /// Список без вложенности становится деревом по местам, а имена находятся в тексте.
    #[test]
    fn flat_answer_becomes_a_tree() {
        let dir = crate::infra::util::TempDir::new("flat");
        let path = dir.join("a.js");
        std::fs::write(&path, "class A {\n  /* 😀 */ run() {\n  }\n}\nlet b;\n").unwrap();
        let buffer = pepe_core::Buffer::open(&path).unwrap();
        let symbol = |name: &str, range: Value| json!({"name": name, "kind": 6, "location": {"uri": "file:///a.js", "range": range}});
        let symbols = read(
            json!([
                symbol("b", range((4, 0), (4, 6))),
                symbol("run", range((1, 2), (2, 3))),
                symbol("A", range((0, 0), (3, 1))),
            ]),
            &buffer,
        );
        let places: Vec<_> = (symbols.iter())
            .map(|it| {
                (
                    &*it.name,
                    it.depth,
                    it.name_start.line,
                    it.name_start.column,
                )
            })
            .collect();
        assert_eq!(places, [("A", 0, 0, 6), ("run", 1, 1, 10), ("b", 0, 4, 4)]);
    }

    /// Вложенность дерева ответа, начало имени из `selectionRange` и места за концом текста.
    #[test]
    fn nested_answer_keeps_its_depth() {
        let dir = crate::infra::util::TempDir::new("nested");
        let path = dir.join("a.js");
        std::fs::write(&path, "class A { run() {} }").unwrap();
        let buffer = pepe_core::Buffer::open(&path).unwrap();
        let leaf = json!({"name": "c", "kind": 7, "range": range((0, 15), (1, 3)),
            "selectionRange": range((0, 16), (0, 17))});
        let method = json!({"name": "run", "kind": 6, "range": range((0, 10), (0, 18)),
            "selectionRange": range((0, 10), (0, 13)), "children": [leaf]});
        let symbols = read(
            json!([{"name": "A", "kind": 5, "range": range((0, 0), (0, 20)),
                "selectionRange": range((0, 6), (0, 7)), "children": [method]}]),
            &buffer,
        );
        let shape: Vec<_> = (symbols.iter())
            .map(|it| (&*it.name, it.depth, it.name_start.column, it.kind))
            .collect();
        assert_eq!(
            shape,
            [
                ("A", 0, 6, SymbolKind::CLASS),
                ("run", 1, 10, SymbolKind::METHOD),
                ("c", 2, 16, SymbolKind::PROPERTY),
            ]
        );
        assert_eq!(symbols[2].end, TextPosition { line: 1, column: 3 });
        // Имя ищется до конца текста, даже если сервер назвал строки за ним.
        let flat = json!([{"name": "gone", "kind": 6, "location":
            {"uri": "file:///a.js", "range": range((0, 2), (5, 0))}}]);
        assert_eq!(read(flat, &buffer)[0].name_start.column, 2);
    }

    #[test]
    fn innermost_part_and_the_parts_around_it() {
        let symbols = [
            part("A", (0, 9), 0),
            part("one", (1, 2), 1),
            part("two", (3, 8), 1),
            part("inner", (4, 5), 2),
            part("B", (10, 12), 0),
        ];
        let innermost = |line| innermost_symbol(&symbols, TextPosition { line, column: 0 });
        assert_eq!(innermost(4), Some(3));
        assert_eq!(innermost(6), Some(2));
        assert_eq!(innermost(9), Some(0));
        assert_eq!(innermost(13), None);
        let outer = |index| outer_symbols(&symbols, index).collect::<Vec<_>>();
        assert_eq!(outer(3), [2, 0]);
        assert!(outer(4).is_empty() && outer(0).is_empty());
    }

    #[test]
    fn matches_stand_with_the_parts_around_them() {
        let symbols = [
            part("Alpha", (0, 9), 0),
            part("one", (1, 2), 1),
            part("run", (3, 8), 1),
            part("inner", (4, 5), 2),
            part("Beta", (10, 12), 0),
            part("rerun", (11, 11), 1),
        ];
        let matching = |typed| {
            let (matches, best) = matching_symbols(&symbols, typed);
            let names: Vec<_> = (matches.iter())
                .map(|it| (&*symbols[it.index].name, it.letters.len()))
                .collect();

            (names, best)
        };
        let expected = vec![("Alpha", 0), ("run", 3), ("Beta", 0), ("rerun", 3)];
        assert_eq!(matching("run"), (expected, 1));
        let expected = vec![("Alpha", 0), ("run", 0), ("inner", 5)];
        assert_eq!(matching("inner"), (expected, 2));
        assert_eq!(matching("").0.len(), symbols.len());
        assert_eq!(matching("").1, 1, "пустое набранное: короткое имя");
        assert_eq!(matching("zzz"), (Vec::new(), 0));
    }
}
