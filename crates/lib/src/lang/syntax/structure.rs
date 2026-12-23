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

        let after_break = |(index, &byte): (usize, &u8)| (byte == b'\n').then_some(index + 1);
        // Без `\r` строки делит один знак: так большой текст проходится в несколько раз быстрее.
        let (starts, has_lone_returns) = match text.contains(&b'\r') {
            true => (
                lines(text).map(|line| line.start).collect(),
                text.iter().enumerate().any(is_lone_return),
            ),
            false => {
                let breaks = text.iter().enumerate().filter_map(after_break);

                (std::iter::once(0).chain(breaks).collect(), false)
            }
        };

        Self {
            starts,
            has_lone_returns,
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

/// Узел или подряд идущие строки подключений, которые можно свернуть, - байты текста.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Block {
    pub bytes: ops::Range<usize>,
    pub is_imports: bool,
}

impl Block {
    /// Первая строка и последняя скрываемая. Последняя строка узла остаётся видна: на ней
    /// закрывающая скобка или тег. Подключения сворачиваются под первым из них целиком.
    fn fold(&self, line_starts: &LineStarts) -> (usize, usize) {
        let first = line_starts.line(self.bytes.start);
        let last = line_starts.line(self.bytes.end.saturating_sub(1));

        (first, if self.is_imports { last } else { last - 1 })
    }
}

/// Блоки дерева разбора, задевшие участки `ranges`: узлы длиной от трёх строк, кроме корня, и подряд
/// идущие подключения. Среди подключений могут быть и не задетые.
pub(super) fn find_blocks(
    tree: &Tree,
    line_starts: &LineStarts,
    ranges: &[ops::Range<usize>],
) -> Vec<Block> {
    let mut blocks = Vec::new();
    // Подключения, идущие подряд на нынешней глубине и выше: глубина, первая и последняя строки, байты.
    let mut imports: Vec<(u32, (usize, usize), ops::Range<usize>)> = Vec::new();
    let add_imports = |blocks: &mut Vec<Block>, (_, (first, last), bytes)| {
        if last > first {
            blocks.push(Block {
                bytes,
                is_imports: true,
            });
        }
    };
    walk(tree, |cursor| {
        let (node, depth) = (cursor.node(), cursor.depth());
        let bytes = node.byte_range();
        let (start, end) = line_starts.node_lines(&node);
        let is_import = IMPORTS.contains(&node.kind());
        while let Some(last_imports) =
            imports.pop_if(|it| it.0 > depth || (it.0 == depth && !is_import))
        {
            add_imports(&mut blocks, last_imports);
        }
        if is_import {
            match imports.last_mut() {
                Some((import_depth, import_lines, import_bytes)) if *import_depth == depth => {
                    import_lines.1 = end;
                    import_bytes.end = bytes.end;
                }
                _ => imports.push((depth, (start, end), bytes.clone())),
            }
        }
        let is_touched = touches(ranges, &bytes);
        if is_touched && node.is_named() && depth > 0 && end >= start + 2 {
            blocks.push(Block {
                bytes,
                is_imports: false,
            });
        }

        // В узле из одной строки сворачивать нечего.
        is_touched && end > start
    });
    for last_imports in imports {
        add_imports(&mut blocks, last_imports);
    }

    blocks
}

/// Свёртки по порядку строк без лишних. У строки одна свёртка: самая внешняя из начинающихся на
/// ней. Из свёрток, кончающихся на одной строке, остаётся начинающаяся раньше: объявление со
/// скобкой на следующей строке сворачивается вместе со скобкой.
pub(super) fn visible_folds<'a>(
    blocks: impl Iterator<Item = &'a Block>,
    line_starts: &LineStarts,
) -> Folds {
    let mut folds: Folds = blocks.map(|block| block.fold(line_starts)).collect();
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
pub(super) fn walk(tree: &Tree, mut visit: impl FnMut(&TreeCursor) -> bool) {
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
