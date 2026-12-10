//! Что известно о коде по дереву разбора: начала строк, свёртки, интерфейсы и их методы,
//! классы, их родители и методы, объявленные имена, части текста вложенных языков.

use pepe_ui::syntax::{Contracts, Place};
use tree_sitter::{Parser, Range, Tree, TreeCursor};

use super::{Language, lines};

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
const METHODS: [&str; 5] = [
    "method_declaration",
    "method_definition",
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

/// Метод класса, у которого есть родитель - интерфейс (трейт) или класс из `extends`: место
/// и имя метода, место и имя родителя. Какой метод родителя он реализует или переопределяет,
/// выясняет окно: по одной записи на каждую пару метода и родителя класса.
#[derive(Clone, Debug, PartialEq)]
pub struct ImplementedMethod {
    pub method: Place,
    pub method_name: String,
    pub interface: Place,
    pub interface_name: String,
    /// Родитель - класс из `extends`, а не интерфейс.
    pub extends: bool,
}

pub type ImplementedMethods = Vec<ImplementedMethod>;

/// Класс файла: имя, место имени и его методы с местами имён. У методов, которые
/// переопределяют наследники, окно ставит знак.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassMethods {
    pub name: String,
    pub at: Place,
    pub methods: Vec<(String, Place)>,
}

pub type Classes = Vec<ClassMethods>;

/// Что объявлено в файле родителя или наследника: методы (имя, строка, символ имени) и
/// родитель первого класса из `extends` с местом имени.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    pub methods: Vec<(String, usize, usize)>,
    pub base: Option<(String, Place)>,
}

/// Виды узлов классов, списков их интерфейсов, их родителя из `extends` и их методов.
const CLASSES: [&str; 3] = [
    "class_declaration",
    "abstract_class_declaration",
    "impl_item",
];
const CLAUSES: [&str; 2] = ["class_interface_clause", "implements_clause"];
const BASES: [&str; 2] = ["base_clause", "extends_clause"];
const DEFINED: [&str; 3] = ["method_declaration", "method_definition", "function_item"];

/// Имя узла `node` без пространства имён и параметров типа и место его начала.
fn short_name(node: tree_sitter::Node, text: &[u8], starts: &LineStarts) -> (Place, String) {
    let whole = String::from_utf8_lossy(&text[node.byte_range()]).into_owned();
    let plain = whole.split('<').next().unwrap_or_default().trim_end();
    let last = plain
        .rsplit(['\\', ':', '.'])
        .next()
        .unwrap_or_default()
        .to_owned();
    let shift = plain.len() - last.len();

    (starts.place(text, node.start_byte() + shift), last)
}

/// Узлы-списки класса `node` видов `kinds`: прямо в классе либо на уровень глубже, как
/// в TypeScript; что в них названо.
fn listed<'a>(node: tree_sitter::Node<'a>, kinds: &[&str]) -> Vec<tree_sitter::Node<'a>> {
    let mut walk = node.walk();
    let children: Vec<_> = node.children(&mut walk).collect();
    let deeper = children.iter().flat_map(|child| {
        let mut walk = child.walk();

        child.children(&mut walk).collect::<Vec<_>>()
    });
    let clauses =
        (children.iter().copied().chain(deeper)).filter(|child| kinds.contains(&child.kind()));

    clauses
        .flat_map(|clause| {
            let mut walk = clause.walk();

            clause.named_children(&mut walk).collect::<Vec<_>>()
        })
        .collect()
}

/// Родитель класса `node` из `extends`: первое названное, без параметров типа.
fn base(node: tree_sitter::Node, text: &[u8], starts: &LineStarts) -> Option<(Place, String)> {
    let first = listed(node, &BASES).into_iter().next()?;

    Some(short_name(first, text, starts))
}

/// Методы тела класса `node`: имя и место имени.
fn class_methods(
    node: tree_sitter::Node,
    text: &[u8],
    starts: &LineStarts,
) -> Vec<(String, Place)> {
    let body = node.child_by_field_name("body");
    let mut walk = node.walk();
    let methods = body
        .into_iter()
        .flat_map(|body| body.children(&mut walk).collect::<Vec<_>>());

    methods
        .filter(|method| DEFINED.contains(&method.kind()))
        .filter_map(|method| method.child_by_field_name("name"))
        .map(|name| {
            let word = String::from_utf8_lossy(&text[name.byte_range()]).into_owned();

            (word, starts.place(text, name.start_byte()))
        })
        .collect()
}

pub(super) fn implemented_methods(
    tree: &Tree,
    text: &[u8],
    starts: &LineStarts,
) -> ImplementedMethods {
    let mut found = Vec::new();
    walk(tree, |cursor| {
        let node = cursor.node();
        if !CLASSES.contains(&node.kind()) {
            return;
        }
        let interfaces = (node.child_by_field_name("trait").into_iter())
            .chain(listed(node, &CLAUSES))
            .map(|named| (short_name(named, text, starts), false));
        let parents: Vec<_> = (base(node, text, starts).map(|named| (named, true)))
            .into_iter()
            .chain(interfaces)
            .collect();
        for (word, method) in class_methods(node, text, starts) {
            for ((interface, interface_name), extends) in &parents {
                found.push(ImplementedMethod {
                    method,
                    method_name: word.clone(),
                    interface: *interface,
                    interface_name: interface_name.clone(),
                    extends: *extends,
                });
            }
        }
    });

    found
}

/// Классы файла, которые можно наследовать, с их методами.
pub(super) fn declared_classes(tree: &Tree, text: &[u8], starts: &LineStarts) -> Classes {
    let mut found = Vec::new();
    walk(tree, |cursor| {
        let node = cursor.node();
        let inheritable = ["class_declaration", "abstract_class_declaration"];
        let name = Some(node)
            .filter(|node| inheritable.contains(&node.kind()))
            .and_then(|node| node.child_by_field_name("name"));
        if let Some(name) = name {
            found.push(ClassMethods {
                name: String::from_utf8_lossy(&text[name.byte_range()]).into_owned(),
                at: starts.place(text, name.start_byte()),
                methods: class_methods(node, text, starts),
            });
        }
    });

    found
}

/// Что объявлено в тексте файла родителя или наследника на языке `language`: методы
/// (по ним метод класса находит свой метод в файле родителя) и родитель первого класса.
pub fn declared(language: Language, text: &[u8]) -> Outline {
    let mut parser = Parser::new();
    let tree = language
        .grammar()
        .ok()
        .filter(|(grammar, _)| parser.set_language(grammar).is_ok())
        .and_then(|_| parser.parse(text, None));
    let Some(tree) = tree else {
        return Outline::default();
    };
    let starts = LineStarts::new(text);
    let mut found = Outline::default();
    walk(&tree, |cursor| {
        let node = cursor.node();
        if found.base.is_none() && CLASSES.contains(&node.kind()) {
            found.base = base(node, text, &starts).map(|(place, name)| (name, place));
        }
        let name = Some(node)
            .filter(|node| METHODS.contains(&node.kind()))
            .and_then(|node| node.child_by_field_name("name"));
        if let Some(name) = name {
            let place = starts.place(text, name.start_byte());
            let word = String::from_utf8_lossy(&text[name.byte_range()]).into_owned();
            found.methods.push((word, place.line, place.column));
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
