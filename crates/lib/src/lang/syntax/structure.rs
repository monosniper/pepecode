//! Что известно о коде по дереву разбора: начала строк, свёртки, интерфейсы и их методы,
//! части текста вложенных языков.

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

    /// Строка, в которой лежит байт `at`.
    fn line(&self, at: usize) -> usize {
        self.0
            .partition_point(|&start| start <= at)
            .saturating_sub(1)
    }

    /// Место байта `at`: строка и символ в ней.
    fn position(&self, text: &[u8], at: usize) -> CharPosition {
        let line = self.line(at);

        CharPosition {
            line,
            column: String::from_utf8_lossy(&text[self.0[line]..at])
                .chars()
                .count(),
        }
    }
}

/// Места, где код можно свернуть: строка, которая останется видна, и последняя скрываемая.
pub type Folds = Vec<(usize, usize)>;

/// Виды узлов, объявляющих то, что реализуют в другом месте: интерфейс PHP и TypeScript,
/// трейт Rust, и виды узлов их методов.
const CONTRACTS: [&str; 2] = ["interface_declaration", "trait_item"];
const METHODS: [&str; 5] = [
    "method_declaration",
    "method_definition",
    "method_signature",
    "function_signature_item",
    "function_item",
];

/// Имена интерфейсов (трейтов) и их методов в дереве разбора. У таких строк редактор
/// показывает значок перехода к реализациям.
pub(super) fn interface_names(tree: &Tree, text: &[u8], starts: &LineStarts) -> InterfaceNames {
    let mut found = Vec::new();
    walk(tree, |position| {
        let node = position.node();
        // Предки ищутся только у методов: подъём к родителю в tree-sitter - спуск от корня.
        let owner = match (
            CONTRACTS.contains(&node.kind()),
            METHODS.contains(&node.kind()),
        ) {
            (true, _) => Some(node),
            (false, true) => std::iter::successors(node.parent(), |above| above.parent())
                .take(4)
                .find(|above| CONTRACTS.contains(&above.kind())),
            (false, false) => None,
        };
        // Метод считается, только если у его интерфейса есть имя.
        let names = node
            .child_by_field_name("name")
            .zip(owner.and_then(|owner| owner.child_by_field_name("name")));
        if let Some((name, _)) = names {
            found.push(starts.position(text, name.start_byte()));
        }
    });

    found
}

/// Виды узлов подключений: `use` в PHP и Rust, `import` в JavaScript и TypeScript.
const IMPORTS: [&str; 3] = [
    "namespace_use_declaration",
    "use_declaration",
    "import_statement",
];

/// Добавляет в `found` свёртки дерева разбора: узлы длиной от трёх строк, кроме корня. Последняя
/// строка узла остаётся видна: на ней закрывающая скобка или тег.
pub(super) fn folds(tree: Option<&Tree>, starts: &LineStarts, found: &mut Folds) {
    let Some(tree) = tree else {
        return;
    };
    // Последняя строка узла: узел, кончающийся переводом строки, не занимает следующую.
    let last = |node: &tree_sitter::Node| starts.line(node.end_byte().saturating_sub(1));
    walk(tree, |position| {
        let node = position.node();
        let (start, end) = (starts.line(node.start_byte()), last(&node));
        if node.is_named() && position.depth() > 0 && end >= start + 2 {
            found.push((start, end - 1));
        }
        // Подряд идущие строки подключений сворачиваются вместе под первой из них.
        let import = |node: &tree_sitter::Node| IMPORTS.contains(&node.kind());
        if import(&node) && !node.prev_sibling().is_some_and(|before| import(&before)) {
            let run = std::iter::successors(Some(node), |node| node.next_sibling().filter(import));
            let end = run.last().map_or(end, |tail| last(&tail));
            if end > start {
                found.push((start, end));
            }
        }
    });
}

/// Участки узлов вида `kind` в дереве разбора; с `parent` - только лежащих в узле такого вида.
pub(super) fn parts(tree: &Tree, kind: &str, parent: Option<&str>) -> Vec<Range> {
    let mut found = Vec::new();
    walk(tree, |position| {
        let node = position.node();
        // Сначала вид узла: подъём к родителю в tree-sitter - спуск от корня.
        let inside = || {
            parent.is_none_or(|parent| node.parent().is_some_and(|above| above.kind() == parent))
        };
        if node.kind() == kind && !node.byte_range().is_empty() && inside() {
            found.push(node.range());
        }
    });

    found
}

/// Обходит дерево разбора в глубину, показывая `visit` каждый узел.
fn walk(tree: &Tree, mut visit: impl FnMut(&TreeCursor)) {
    let mut position = tree.walk();
    loop {
        visit(&position);
        // Вниз, иначе вправо, иначе вверх до первого правого соседа.
        if position.goto_first_child() {
            continue;
        }
        while !position.goto_next_sibling() {
            if !position.goto_parent() {
                return;
            }
        }
    }
}
