//! Находит по дереву разбора свёртки, имена интерфейсов и их методов и участки текста, написанные
//! на вложенных языках.

use pepe_ui::syntax::{CharPosition, InterfaceNames};
use tree_sitter::{Range, Tree, TreeCursor};

use super::lines;

/// Начала строк текста в байтах. Строки делятся, как в `lines`: номера строк из дерева разбора
/// считают только `\n` и не годятся.
pub(super) struct LineStarts(Vec<usize>);

impl LineStarts {
    pub fn new(text: &[u8]) -> Self {
        Self(lines(text).map(|line| line.start).collect())
    }

    /// Строка, в которой лежит байт `byte`.
    fn line(&self, byte: usize) -> usize {
        self.0
            .partition_point(|&start| start <= byte)
            .saturating_sub(1)
    }

    /// Место байта `byte`: строка и символ в ней.
    fn position(&self, text: &[u8], byte: usize) -> CharPosition {
        let line = self.line(byte);

        CharPosition {
            line,
            column: String::from_utf8_lossy(&text[self.0[line]..byte])
                .chars()
                .count(),
        }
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

/// Имена интерфейсов (трейтов) и их методов в дереве разбора. У таких строк редактор
/// показывает значок перехода к реализациям.
pub(super) fn find_interface_names(
    tree: &Tree,
    text: &[u8],
    line_starts: &LineStarts,
) -> InterfaceNames {
    let mut name_positions = Vec::new();
    walk(tree, |cursor| {
        let node = cursor.node();
        // Предки ищутся только у методов: чтобы найти родителя, tree-sitter спускается от корня.
        let contract = match (
            CONTRACTS.contains(&node.kind()),
            METHODS.contains(&node.kind()),
        ) {
            (true, _) => Some(node),
            (false, true) => std::iter::successors(node.parent(), |ancestor| ancestor.parent())
                .take(4)
                .find(|ancestor| CONTRACTS.contains(&ancestor.kind())),
            (false, false) => None,
        };
        // Метод считается, только если у его интерфейса есть имя.
        let names = node
            .child_by_field_name("name")
            .zip(contract.and_then(|contract| contract.child_by_field_name("name")));
        if let Some((name, _)) = names {
            name_positions.push(line_starts.position(text, name.start_byte()));
        }
    });

    name_positions
}

/// Виды узлов подключений: `use` в PHP и Rust, `import` в JavaScript и TypeScript.
const IMPORTS: [&str; 3] = [
    "namespace_use_declaration",
    "use_declaration",
    "import_statement",
];

/// Добавляет в `folds` свёртки дерева разбора: узлы длиной от трёх строк, кроме корня. Последняя
/// строка узла остаётся видна: на ней закрывающая скобка или тег.
pub(super) fn collect_folds(tree: Option<&Tree>, line_starts: &LineStarts, folds: &mut Folds) {
    let Some(tree) = tree else {
        return;
    };
    // Последняя строка узла: узел, кончающийся переводом строки, не занимает следующую.
    let last_line = |node: &tree_sitter::Node| line_starts.line(node.end_byte().saturating_sub(1));
    walk(tree, |cursor| {
        let node = cursor.node();
        let (start, end) = (line_starts.line(node.start_byte()), last_line(&node));
        if node.is_named() && cursor.depth() > 0 && end >= start + 2 {
            folds.push((start, end - 1));
        }
        // Подряд идущие строки подключений сворачиваются вместе под первой из них.
        let is_import = |node: &tree_sitter::Node| IMPORTS.contains(&node.kind());
        if is_import(&node)
            && !node
                .prev_sibling()
                .is_some_and(|sibling| is_import(&sibling))
        {
            let imports =
                std::iter::successors(Some(node), |node| node.next_sibling().filter(is_import));
            let end = imports
                .last()
                .map_or(end, |last_import| last_line(&last_import));
            if end > start {
                folds.push((start, end));
            }
        }
    });
}

/// Участки узлов вида `kind` в дереве разбора; с `parent` - только лежащих в узле такого вида.
pub(super) fn node_ranges(tree: &Tree, kind: &str, parent: Option<&str>) -> Vec<Range> {
    let mut ranges = Vec::new();
    walk(tree, |cursor| {
        let node = cursor.node();
        // Вид узла проверяется раньше родителя: чтобы найти родителя, tree-sitter спускается от
        // корня.
        let is_inside_parent = || {
            parent.is_none_or(|parent| {
                node.parent()
                    .is_some_and(|node_parent| node_parent.kind() == parent)
            })
        };
        if node.kind() == kind && !node.byte_range().is_empty() && is_inside_parent() {
            ranges.push(node.range());
        }
    });

    ranges
}

/// Обходит дерево разбора в глубину и зовёт `visit` на каждом узле.
fn walk(tree: &Tree, mut visit: impl FnMut(&TreeCursor)) {
    let mut cursor = tree.walk();
    loop {
        visit(&cursor);
        // Сначала к первому ребёнку; если его нет - к правому соседу, а если нет и соседа - вверх,
        // пока он не найдётся у предка.
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}
