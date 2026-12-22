//! Находит по дереву разбора свёртки, имена интерфейсов и их методов и участки текста, написанные
//! на вложенных языках.

use std::{cmp::Reverse, ops};

use pepe_ui::syntax::CharPosition;
use tree_sitter::{Node, Point, Range, Tree, TreeCursor};

use super::{byte_edits::touches, lines};

/// Начала строк текста в байтах. Строки делятся, как в `lines`: номера строк из дерева разбора
/// считают только `\n` и годятся, если одиночных `\r` в тексте нет.
pub(super) struct LineStarts {
    starts: Vec<usize>,
    pub has_lone_returns: bool,
}

impl LineStarts {
    pub fn new(text: &[u8]) -> Self {
        let is_lone_return =
            |(index, &byte): (usize, &u8)| byte == b'\r' && text.get(index + 1) != Some(&b'\n');

        Self {
            starts: lines(text).map(|line| line.start).collect(),
            has_lone_returns: text.iter().enumerate().any(is_lone_return),
        }
    }

    pub fn count(&self) -> usize {
        self.starts.len()
    }

    pub fn start(&self, line: usize) -> usize {
        self.starts[line]
    }

    /// Конец строки без её перевода строки.
    pub fn end(&self, text: &[u8], line: usize) -> usize {
        let Some(&next_start) = self.starts.get(line + 1) else {
            return text.len();
        };
        let line_text = &text[self.starts[line]..next_start];
        let break_length = if line_text.ends_with(b"\r\n") { 2 } else { 1 };

        next_start - break_length
    }

    /// Строка, в которой лежит байт `byte`.
    pub fn line(&self, byte: usize) -> usize {
        self.starts
            .partition_point(|&start| start <= byte)
            .saturating_sub(1)
    }

    /// Место байта `byte` для tree-sitter.
    pub fn point(&self, byte: usize) -> Point {
        let row = self.line(byte);

        Point {
            row,
            column: byte - self.starts[row],
        }
    }

    /// Участок `bytes` для tree-sitter.
    pub fn tree_range(&self, bytes: ops::Range<usize>) -> Range {
        Range {
            start_byte: bytes.start,
            end_byte: bytes.end,
            start_point: self.point(bytes.start),
            end_point: self.point(bytes.end),
        }
    }

    /// Место байта `byte`: строка и символ в ней.
    pub fn position(&self, text: &[u8], byte: usize) -> CharPosition {
        let line = self.line(byte);

        CharPosition {
            line,
            column: String::from_utf8_lossy(&text[self.starts[line]..byte])
                .chars()
                .count(),
        }
    }

    /// Первая и последняя строки узла. Узел, кончающийся переводом строки, не занимает следующую.
    fn node_lines(&self, node: &Node) -> (usize, usize) {
        if self.has_lone_returns {
            let last_byte = node.end_byte().saturating_sub(1);

            return (self.line(node.start_byte()), self.line(last_byte));
        }
        let end = node.end_position();
        let last_line = match end.column {
            0 => end.row.saturating_sub(1),
            _ => end.row,
        };

        (node.start_position().row, last_line)
    }
}

/// Места, где код можно свернуть: строка, которая останется видна, и последняя скрываемая.
pub type Folds = Vec<(usize, usize)>;

/// Виды узлов, объявляющих то, что реализуют в другом месте: интерфейс PHP и TypeScript,
/// трейт Rust.
const CONTRACTS: [&str; 2] = ["interface_declaration", "trait_item"];
/// Виды узлов методов.
const METHODS: [&str; 5] = [
    "method_declaration",
    "method_definition",
    "method_signature",
    "function_signature_item",
    "function_item",
];
/// На сколько уровней ниже интерфейса лежит его метод, самое большее.
const MAX_METHOD_DEPTH: u32 = 4;

/// Имена интерфейсов (трейтов) и их методов в участках `ranges` дерева разбора, и интерфейсы,
/// задетые этими участками: их имена и имена их методов перечислены все. У строк с именами редактор
/// показывает значок перехода к реализациям.
pub(super) fn find_interface_names(
    tree: &Tree,
    ranges: &[ops::Range<usize>],
) -> (Vec<usize>, Vec<ops::Range<usize>>) {
    let (mut names, mut found_contracts) = (Vec::new(), Vec::new());
    // Глубина интерфейсов над нынешним узлом и есть ли у них имя.
    let mut contracts: Vec<(u32, bool)> = Vec::new();
    walk(tree, |cursor| {
        let (node, depth) = (cursor.node(), cursor.depth());
        while contracts.last().is_some_and(|contract| contract.0 >= depth) {
            contracts.pop();
        }
        let is_inside_contract = !contracts.is_empty();
        if !is_inside_contract && !touches(ranges, &node.byte_range()) {
            return false;
        }
        let is_contract = CONTRACTS.contains(&node.kind());
        let has_named_contract = match contracts.last() {
            _ if is_contract => true,
            Some(&(contract_depth, has_name)) if METHODS.contains(&node.kind()) => {
                has_name && depth - contract_depth <= MAX_METHOD_DEPTH
            }
            _ => false,
        };
        if is_contract || has_named_contract {
            let name = node.child_by_field_name("name");
            if is_contract {
                contracts.push((depth, name.is_some()));
                found_contracts.push(node.byte_range());
            }
            names.extend(name.map(|name| name.start_byte()));
        }

        true
    });

    (names, found_contracts)
}

/// Виды узлов подключений: `use` в PHP и Rust, `import` в JavaScript и TypeScript.
const IMPORTS: [&str; 3] = [
    "namespace_use_declaration",
    "use_declaration",
    "import_statement",
];

/// Добавляет в `folds` свёртки дерева разбора: узлы длиной от трёх строк, кроме корня. Последняя
/// строка узла остаётся видна: на ней закрывающая скобка или тег. Подряд идущие строки подключений
/// сворачиваются вместе под первой из них.
pub(super) fn collect_folds(tree: &Tree, line_starts: &LineStarts, folds: &mut Folds) {
    // Подключения, идущие подряд на нынешней глубине и выше: глубина и строки.
    let mut imports: Vec<(u32, usize, usize)> = Vec::new();
    let add_imports = |folds: &mut Folds, (_, start, end): (u32, usize, usize)| {
        if end > start {
            folds.push((start, end));
        }
    };
    walk(tree, |cursor| {
        let (node, depth) = (cursor.node(), cursor.depth());
        let (start, end) = line_starts.node_lines(&node);
        let is_import = IMPORTS.contains(&node.kind());
        while let Some(last_imports) =
            imports.pop_if(|it| it.0 > depth || (it.0 == depth && !is_import))
        {
            add_imports(folds, last_imports);
        }
        if is_import {
            match imports.last_mut() {
                Some(last_imports) if last_imports.0 == depth => last_imports.2 = end,
                _ => imports.push((depth, start, end)),
            }
        }
        if node.is_named() && depth > 0 && end >= start + 2 {
            folds.push((start, end - 1));
        }

        // В узле из одной строки сворачивать нечего.
        end > start
    });
    for last_imports in imports {
        add_imports(folds, last_imports);
    }
}

/// Свёртки по порядку строк без лишних. У строки одна свёртка: самая внешняя из начинающихся на
/// ней. Из свёрток, кончающихся на одной строке, остаётся начинающаяся раньше: объявление со
/// скобкой на следующей строке сворачивается вместе со скобкой.
pub(super) fn visible_folds(mut folds: Folds) -> Folds {
    folds.sort_by_key(|&(head, last)| (head, Reverse(last)));
    folds.dedup_by_key(|fold| fold.0);
    folds.sort_by_key(|&(head, last)| (last, head));
    folds.dedup_by_key(|fold| fold.1);
    folds.sort_unstable();

    folds
}

/// Узлы вида `kind`, задевшие участки `ranges` дерева разбора; с `parent` - только лежащие в узле
/// такого вида.
pub(super) fn node_ranges(
    tree: &Tree,
    (kind, parent): (&str, Option<&str>),
    ranges: &[ops::Range<usize>],
) -> Vec<ops::Range<usize>> {
    let mut found = Vec::new();
    walk(tree, |cursor| {
        let node = cursor.node();
        if !touches(ranges, &node.byte_range()) {
            return false;
        }
        // Вид узла проверяется раньше родителя: чтобы найти родителя, tree-sitter спускается от
        // корня.
        let is_inside_parent = || {
            parent.is_none_or(|parent| {
                node.parent()
                    .is_some_and(|node_parent| node_parent.kind() == parent)
            })
        };
        if node.kind() == kind && !node.byte_range().is_empty() && is_inside_parent() {
            found.push(node.byte_range());
        }

        true
    });

    found
}

/// Обходит дерево разбора в глубину и зовёт `visit` на каждом узле; если тот вернул `false`, внутрь
/// узла не заходит.
fn walk(tree: &Tree, mut visit: impl FnMut(&TreeCursor) -> bool) {
    let mut cursor = tree.walk();
    loop {
        // Сначала к первому ребёнку; если его нет - к правому соседу, а если нет и соседа - вверх,
        // пока он не найдётся у предка.
        if visit(&cursor) && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}
