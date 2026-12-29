//! Находит в дереве разбора объявления: типы, функции, методы, поля, постоянные. Из них
//! складывается структура файла, для которого её не отдаёт языковой сервер.

use std::ops::Range;

use lsp_types::SymbolKind;
use pepe_core::TextPosition;
use tree_sitter::{Node, Tree};

use super::structure::{LineStarts, walk};
use crate::hints::breadcrumbs::Symbol;

/// Вид символа по виду узла, который его объявляет. Одинаковые узлы разных грамматик значат одно и
/// то же, поэтому таблица одна на все языки.
fn declared_kind(node: &Node) -> Option<SymbolKind> {
    let has_field = |name: &str| node.child_by_field_name(name).is_some();

    Some(match node.kind() {
        "namespace_definition" | "internal_module" | "module" | "mod_item" => SymbolKind::NAMESPACE,
        "class_declaration"
        | "abstract_class_declaration"
        | "class_definition"
        | "class"
        | "trait_declaration" => SymbolKind::CLASS,
        "class_specifier" if has_field("body") => SymbolKind::CLASS,
        "struct_item" | "union_item" | "record_declaration" => SymbolKind::STRUCT,
        // Без тела это упоминание типа, а не объявление.
        "struct_specifier" | "union_specifier" if has_field("body") => SymbolKind::STRUCT,
        "impl_item" => SymbolKind::OBJECT,
        "interface_declaration" | "trait_item" => SymbolKind::INTERFACE,
        "enum_declaration" | "enum_item" => SymbolKind::ENUM,
        "enum_specifier" if has_field("body") => SymbolKind::ENUM,
        "enum_case" | "enum_variant" | "enum_constant" | "enumerator" => SymbolKind::ENUM_MEMBER,
        "type_spec" | "type_alias" | "type_alias_declaration" | "type_item" => {
            match node.child_by_field_name("type").map(|it| it.kind()) {
                Some("struct_type") => SymbolKind::STRUCT,
                Some("interface_type") => SymbolKind::INTERFACE,
                _ => SymbolKind::CLASS,
            }
        }
        "function_definition"
        | "function_declaration"
        | "generator_function_declaration"
        | "function_item"
        | "function_signature_item"
        | "macro_definition" => SymbolKind::FUNCTION,
        "variable_declarator" => {
            let value = node.child_by_field_name("value")?;
            let is_function = matches!(
                value.kind(),
                "arrow_function" | "function_expression" | "generator_function"
            );

            return is_function.then_some(SymbolKind::FUNCTION);
        }
        "method_declaration"
        | "method_definition"
        | "method_signature"
        | "abstract_method_signature"
        | "method"
        | "singleton_method" => SymbolKind::METHOD,
        "constructor_declaration" => SymbolKind::CONSTRUCTOR,
        "property_element"
        | "public_field_definition"
        | "field_definition"
        | "property_signature"
        | "field_declaration" => SymbolKind::FIELD,
        "const_item" | "static_item" | "const_spec" | "const_element" => SymbolKind::CONSTANT,
        _ => return None,
    })
}

/// Байты имени, которое объявляет узел.
fn name_range(node: &Node) -> Option<Range<usize>> {
    if node.kind() == "impl_item" {
        // `impl Trait for Type`: имени нет, его заменяет заголовок до тела или условий `where`.
        let mut cursor = node.walk();
        let end = (node.children(&mut cursor))
            .find(|child| matches!(child.kind(), "declaration_list" | "where_clause" | ";"))
            .map_or(node.end_byte(), |child| child.start_byte());

        return Some(node.start_byte()..end);
    }
    let name = ["name", "property"]
        .iter()
        .find_map(|field| node.child_by_field_name(field));
    if let Some(name) = name {
        return Some(name.byte_range());
    }
    if node.kind() == "const_element" {
        return node.named_child(0).map(|name| name.byte_range());
    }
    // В C имя функции и поля лежит внутри описателей: `*(name)(int)`.
    let mut declarator = node.child_by_field_name("declarator")?;
    while let Some(inner) = declarator.child_by_field_name("declarator") {
        declarator = inner;
    }

    Some(
        (declarator.child_by_field_name("name"))
            .unwrap_or(declarator)
            .byte_range(),
    )
}

/// Принадлежат ли функции внутри символа такого вида ему: тогда это методы.
fn owns_methods(kind: SymbolKind) -> bool {
    [
        SymbolKind::CLASS,
        SymbolKind::STRUCT,
        SymbolKind::OBJECT,
        SymbolKind::INTERFACE,
        SymbolKind::ENUM,
    ]
    .contains(&kind)
}

/// Объявления дерева `tree` текста `text` по порядку, вложенные - сразу за внешним.
pub(super) fn declarations(tree: &Tree, text: &[u8], lines: &LineStarts) -> Vec<Symbol> {
    let mut symbols: Vec<Symbol> = Vec::new();
    // Объявления, внутри которых стоит нынешний узел: глубина в дереве и вид.
    let mut outer: Vec<(u32, SymbolKind)> = Vec::new();
    let position = |byte: usize| {
        let position = lines.position(text, byte);

        TextPosition {
            line: position.line,
            column: position.column,
        }
    };
    walk(tree, |cursor| {
        let (node, depth) = (cursor.node(), cursor.depth());
        while outer
            .pop_if(|(outer_depth, _)| *outer_depth >= depth)
            .is_some()
        {}
        let declared = (node.is_named())
            .then(|| declared_kind(&node))
            .flatten()
            .zip(name_range(&node))
            .filter(|(_, name)| !name.is_empty());
        let Some((kind, name)) = declared else {
            return true;
        };
        let kind = match outer.last() {
            Some(&(_, owner)) if kind == SymbolKind::FUNCTION && owns_methods(owner) => {
                SymbolKind::METHOD
            }
            _ => kind,
        };
        let words = String::from_utf8_lossy(&text[name.clone()]);
        symbols.push(Symbol {
            name: words.split_whitespace().collect::<Vec<_>>().join(" "),
            kind,
            start: position(node.start_byte()),
            end: position(node.end_byte()),
            name_start: position(name.start),
            depth: outer.len(),
        });
        outer.push((depth, kind));

        true
    });

    symbols
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::lang::syntax::{Language, syntax_tree::parse_snapshot};

    /// Объявления текста `text`: отступ по вложенности, вид и имя.
    fn outline(name: &str, language: Language, text: &str) -> Vec<String> {
        let dir = crate::infra::util::TempDir::new("declarations");
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        let snapshot = pepe_core::Buffer::open(&path).unwrap().snapshot();
        let parsed =
            parse_snapshot(&mut HashMap::new(), &language.into(), &snapshot, None).unwrap();
        let symbols = parsed.syntax_tree.unwrap().declarations();

        (symbols.iter())
            .map(|it| format!("{}{:?} {}", " ".repeat(it.depth), it.kind, it.name))
            .collect()
    }

    #[test]
    fn rust_items_are_nested_in_their_blocks() {
        let text = "mod m { const A: u8 = 1; static B: u8 = 2; }\n\
            struct S<T> { f: T }\nunion U { a: u8 }\nenum E { One, Two(u8) }\ntype N = u8;\n\
            trait T { fn sign(&self); }\n\
            impl<T> T\n    for S<T> where T: Copy { fn run() { fn inner() {} } }\n\
            macro_rules! mac { () => {} }\nfn free() { let x = 1; }\n";
        assert_eq!(
            outline("a.rs", Language::Rust, text),
            [
                "Namespace m",
                " Constant A",
                " Constant B",
                "Struct S",
                " Field f",
                "Struct U",
                " Field a",
                "Enum E",
                " EnumMember One",
                " EnumMember Two",
                "Class N",
                "Interface T",
                " Method sign",
                "Object impl<T> T for S<T>",
                " Method run",
                "  Function inner",
                "Function mac",
                "Function free",
            ]
        );
    }

    #[test]
    fn php_script_and_python_declare_classes_with_members() {
        let php = "<?php\nnamespace App;\nconst Z = 1;\ninterface I { function a(); }\n\
            trait Q {}\nenum Suit { case Hearts; }\n\
            class C { const X = 1; public $p = 2; function run() {} }\nfunction f() {}\n";
        assert_eq!(
            outline("a.php", Language::Php, php),
            [
                "Namespace App",
                "Constant Z",
                "Interface I",
                " Method a",
                "Class Q",
                "Enum Suit",
                " EnumMember Hearts",
                "Class C",
                " Constant X",
                " Field $p",
                " Method run",
                "Function f",
            ]
        );
        let script = "namespace N { }\nabstract class A { x = 1; run() {} abstract y(): void }\n\
            interface I { a: string; b(): void }\ntype T = string;\nenum E { A }\n\
            const f = () => 1, n = 2;\nfunction* g() {}\n";
        assert_eq!(
            outline("a.ts", Language::Typescript, script),
            [
                "Namespace N",
                "Class A",
                " Field x",
                " Method run",
                " Method y",
                "Interface I",
                " Field a",
                " Method b",
                "Class T",
                "Enum E",
                "Function f",
                "Function g",
            ]
        );
        let javascript = "class A { x = 1; run() {} }\n";
        assert_eq!(
            outline("a.js", Language::Javascript, javascript),
            ["Class A", " Field x", " Method run"]
        );
        let python = "class A:\n    def run(self):\n        pass\ndef free():\n    pass\n";
        assert_eq!(
            outline("a.py", Language::Python, python),
            ["Class A", " Method run", "Function free"]
        );
    }

    #[test]
    fn compiled_languages_name_what_they_declare() {
        let go_source = "package p\nconst A = 1\ntype S struct { F int }\ntype I interface {}\n\
            type N int\nfunc (s S) Run() {}\nfunc free() {}\n";
        assert_eq!(
            outline("a.go", Language::Go, go_source),
            [
                "Constant A",
                "Struct S",
                " Field F",
                "Interface I",
                "Class N",
                "Method Run",
                "Function free",
            ]
        );
        let java = "class A { int f = 1; A() {} void run() { int local = 2; } }\n\
            record R(int a) {}\nenum E { ONE }\n";
        assert_eq!(
            outline("a.java", Language::Java, java),
            [
                "Class A",
                " Field f",
                " Constructor A",
                " Method run",
                "Struct R",
                "Enum E",
                " EnumMember ONE",
            ]
        );
        let c = "struct S { int *f; };\nstruct S one;\nunion U { int a; };\nenum E { ONE };\n\
            enum E two;\nstatic char *name(int a) { return 0; }\n";
        assert_eq!(
            outline("a.c", Language::C, c),
            [
                "Struct S",
                " Field f",
                "Struct U",
                " Field a",
                "Enum E",
                " EnumMember ONE",
                "Function name",
            ]
        );
        let cpp = "namespace n { class C { void run() {} }; class D; }\n";
        assert_eq!(
            outline("a.cpp", Language::Cpp, cpp),
            ["Namespace n", " Class C", "  Method run"]
        );
        let ruby =
            "module M\n  class A\n    def run\n    end\n    def self.make\n    end\n  end\nend\n";
        assert_eq!(
            outline("a.rb", Language::Ruby, ruby),
            ["Namespace M", " Class A", "  Method run", "  Method make"]
        );
    }

    #[test]
    fn places_are_counted_in_characters() {
        let dir = crate::infra::util::TempDir::new("declarations");
        let path = dir.join("a.rs");
        std::fs::write(&path, "// ы\n/* ы😀 */ fn run() {\n}\n").unwrap();
        let snapshot = pepe_core::Buffer::open(&path).unwrap().snapshot();
        let parsed =
            parse_snapshot(&mut HashMap::new(), &Language::Rust.into(), &snapshot, None).unwrap();
        let [symbol] = &parsed.syntax_tree.unwrap().declarations()[..] else {
            panic!("символ один");
        };
        let at = |line, column| TextPosition { line, column };
        assert_eq!((symbol.start, symbol.end), (at(1, 9), at(2, 1)));
        assert_eq!(symbol.name_start, at(1, 12));
    }
}
