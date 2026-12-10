//! Что известно о коде по дереву разбора: начала строк, свёртки, интерфейсы и их методы,
//! наследники, объявленные имена, части текста вложенных языков.

use pepe_ui::syntax::{Contracts, Place};
use tree_sitter::{Parser, Range, Tree, TreeCursor};

use super::{ImplementedMethod, ImplementedMethods, Language, lines};

/// Начала строк текста в байтах. Строки делятся, как в `lines`: номера строк из дерева разбора
/// считают только `\n` и не годятся.
pub(super) struct LineStarts(Vec<usize>);

impl LineStarts {
    pub(super) fn new(text: &[u8]) -> Self {
        Self(lines(text).map(|line| line.start).collect())
    }

    /// Строка, в которой лежит байт `at`.
    fn line(&self, at: usize) -> usize {
        self.0
            .partition_point(|&start| start <= at)
            .saturating_sub(1)
    }

    /// Место байта `at`: строка и символ в ней.
    fn place(&self, text: &[u8], at: usize) -> Place {
        let line = self.line(at);

        Place {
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
const METHODS: [&str; 4] = [
    "method_declaration",
    "method_signature",
    "function_signature_item",
    "function_item",
];

/// Имена интерфейсов (трейтов) и их методов в дереве разбора. У таких строк редактор
/// показывает знак перехода к реализациям.
pub(super) fn contracts(tree: &Tree, text: &[u8], starts: &LineStarts) -> Contracts {
    let mut found = Vec::new();
    walk(tree, |cursor| {
        let node = cursor.node();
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
            found.push(starts.place(text, name.start_byte()));
        }
    });

    found
}

/// Виды узлов классов, списков их интерфейсов и их методов.
const CLASSES: [&str; 2] = ["class_declaration", "impl_item"];
const CLAUSES: [&str; 2] = ["class_interface_clause", "implements_clause"];
const DEFINED: [&str; 3] = ["method_declaration", "method_definition", "function_item"];

pub(super) fn implemented_methods(
    tree: &Tree,
    text: &[u8],
    starts: &LineStarts,
) -> ImplementedMethods {
    // Имя без пространства имён и параметров типа и место его начала.
    let named = |node: tree_sitter::Node| {
        let whole = String::from_utf8_lossy(&text[node.byte_range()]).into_owned();
        let plain = whole.split('<').next().unwrap_or_default().trim_end();
        let last = plain
            .rsplit(['\\', ':'])
            .next()
            .unwrap_or_default()
            .to_owned();
        let shift = plain.len() - last.len();

        (starts.place(text, node.start_byte() + shift), last)
    };
    let mut found = Vec::new();
    walk(tree, |cursor| {
        let node = cursor.node();
        if CLASSES.contains(&node.kind()) {
            let mut walk = node.walk();
            let children: Vec<_> = node.children(&mut walk).collect();
            // Список интерфейсов - прямо в классе либо на уровень глубже, как в TypeScript.
            let deeper = children.iter().flat_map(|child| {
                let mut walk = child.walk();

                child.children(&mut walk).collect::<Vec<_>>()
            });
            let clauses = children
                .iter()
                .copied()
                .chain(deeper)
                .filter(|child| CLAUSES.contains(&child.kind()));
            let listed = clauses.flat_map(|clause| {
                let mut walk = clause.walk();

                clause.named_children(&mut walk).collect::<Vec<_>>()
            });
            let interfaces: Vec<_> = node
                .child_by_field_name("trait")
                .into_iter()
                .chain(listed)
                .map(named)
                .collect();
            let body = node.child_by_field_name("body");
            let mut walk = node.walk();
            let methods = body
                .into_iter()
                .flat_map(|body| body.children(&mut walk).collect::<Vec<_>>());
            for method in methods.filter(|method| DEFINED.contains(&method.kind())) {
                let Some(name) = method.child_by_field_name("name") else {
                    continue;
                };
                let method = starts.place(text, name.start_byte());
                let word = String::from_utf8_lossy(&text[name.byte_range()]).into_owned();
                for (interface, interface_name) in &interfaces {
                    found.push(ImplementedMethod {
                        method,
                        method_name: word.clone(),
                        interface: *interface,
                        interface_name: interface_name.clone(),
                    });
                }
            }
        }
    });

    found
}

/// Объявления методов в тексте файла интерфейса на языке `language`: имя, строка и символ
/// имени. По ним метод класса находит свой метод в файле интерфейса.
pub fn declared(language: Language, text: &[u8]) -> Vec<(String, usize, usize)> {
    let mut parser = Parser::new();
    let tree = language
        .grammar()
        .ok()
        .filter(|(grammar, _)| parser.set_language(grammar).is_ok())
        .and_then(|_| parser.parse(text, None));
    let Some(tree) = tree else {
        return Vec::new();
    };
    let starts = LineStarts::new(text);
    let mut found = Vec::new();
    walk(&tree, |cursor| {
        let name = Some(cursor.node())
            .filter(|node| METHODS.contains(&node.kind()))
            .and_then(|node| node.child_by_field_name("name"));
        if let Some(name) = name {
            let place = starts.place(text, name.start_byte());
            let word = String::from_utf8_lossy(&text[name.byte_range()]).into_owned();
            found.push((word, place.line, place.column));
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
    walk(tree, |cursor| {
        let node = cursor.node();
        let (start, end) = (starts.line(node.start_byte()), last(&node));
        if node.is_named() && cursor.depth() > 0 && end >= start + 2 {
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
    walk(tree, |cursor| {
        let node = cursor.node();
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
    let mut cursor = tree.walk();
    loop {
        visit(&cursor);
        // Вниз, иначе вправо, иначе вверх до первого правого соседа.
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
