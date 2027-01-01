//! Правила о том, что видит пользователь.
//!
//! Правило 9: строка состояния не читает видов других компонентов, кроме перечисленных здесь.
//! Правило 10: в сообщениях нет голой строки, а сырой текст ошибки не становится словами интерфейса.
//! Правило 11: надпись рисуется только с рамкой, то есть через `Label`.

use std::path::Path;

use quote::ToTokens;
use syn::visit::{self, Visit};
use syn::{Expr, ExprCall, Fields, Item, UseTree, Visibility};

use crate::Finding;
use crate::bounds::{flatten_tokens, is_test, read_sources, strip_tests, token_positions};

pub const STATUS_VIEWS: &str = "Н9";
pub const BARE_STRINGS: &str = "Н10";
pub const FRAMES: &str = "Н11";

const PEPE: &str = "crates/pepe/src";
const LIB: &str = "crates/lib/src";
const TEXT: &str = "crates/ui/src/text";
const DRAW: &str = "crates/ui/src/draw";

/// Чужое, что нужно самой строке, а не сообщениям в ней: модуль, имя и причина.
const ALLOWED_VIEWS: &[(&str, &str, &str)] = &[
    ("config", "Style", "масштаб и шрифты"),
    ("panes", "current_text", "чьи сведения показаны"),
    (
        "updates",
        "UPDATE_CARD",
        "плашка, над которой стоят уведомления",
    ),
];

/// Где живут слова сообщений: файл и типы.
const WORDS: &[(&str, &[&str])] = &[
    ("crates/ui/src/text/wording.rs", &["Wording"]),
    (
        "crates/pepe/src/status/msg.rs",
        &["Notice", "NoticeAction", "Origin", "StatusMsg"],
    ),
];

/// Имена, которыми называют ошибки и вывод программ.
const RAW_NAMES: &[&str] = &["error", "error_output", "failure", "log", "stderr"];

/// Поля фраз, в которых стоит причина.
const REASON_FIELDS: &[&str] = &["error", "failure", "reason"];

/// Исходники каталога без того, что нужно только тестам.
pub(crate) fn sources(root: &Path, directory: &str) -> Result<Vec<(String, syn::File)>, String> {
    let mut sources = Vec::new();
    read_sources(
        &root.join(directory),
        &format!("{directory}/"),
        &mut sources,
    )?;
    sources.retain(|(path, _)| !path.contains("/scenarios/"));
    for (_, syntax) in &mut sources {
        strip_tests(&mut syntax.items, is_test);
    }

    Ok(sources)
}

pub fn check(root: &Path, errors: &mut Vec<Finding>) -> Result<(), String> {
    for (path, syntax) in sources(root, PEPE)? {
        if path.starts_with(&format!("{PEPE}/status/")) {
            check_status_views(&path, &syntax, ALLOWED_VIEWS, errors);
        }
        check_raw_text(&path, &syntax, errors);
    }
    for (path, syntax) in sources(root, LIB)? {
        check_raw_text(&path, &syntax, errors);
    }
    for (path, syntax) in sources(root, TEXT)? {
        check_reasons(&path, &syntax, errors);
    }
    for (path, types) in WORDS {
        let text = std::fs::read_to_string(root.join(path));
        let text = text.map_err(|error| format!("{path}: {error}"))?;
        let syntax = syn::parse_file(&text).map_err(|error| format!("{path}: {error}"))?;
        check_words(path, &syntax, types, errors);
    }
    for (path, syntax) in sources(root, DRAW)? {
        check_frames(&path, &syntax, errors);
    }

    Ok(())
}

/// Чужие виды, которые строке состояния разрешены, а она их уже не читает.
pub fn unused_exceptions(root: &Path) -> Result<Vec<String>, String> {
    let mut errors = Vec::new();
    for (path, syntax) in sources(root, PEPE)? {
        if path.starts_with(&format!("{PEPE}/status/")) {
            check_status_views(&path, &syntax, &[], &mut errors);
        }
    }
    let names = ALLOWED_VIEWS
        .iter()
        .map(|(module, name, _)| format!("{module}::{name}"));
    let is_unused = |name: &String| {
        !errors
            .iter()
            .any(|it| it.text.ends_with(&format!(" {name}")))
    };

    Ok(names.filter(is_unused).collect())
}

/// Пути, названные в файле: импорты и пути в коде, по частям и с номером строки.
#[derive(Default)]
struct Paths(Vec<(Vec<String>, usize)>);

impl Paths {
    fn add_use(&mut self, tree: &UseTree, prefix: &[String]) {
        match tree {
            UseTree::Path(it) => {
                let prefix = [prefix, &[it.ident.to_string()]].concat();
                self.add_use(&it.tree, &prefix);
            }
            UseTree::Group(it) => it.items.iter().for_each(|tree| self.add_use(tree, prefix)),
            UseTree::Name(it) => self.add(prefix, &it.ident),
            UseTree::Rename(it) => self.add(prefix, &it.ident),
            UseTree::Glob(it) => {
                let line = it.star_token.spans[0].start().line;
                self.0.push(([prefix, &["*".to_owned()]].concat(), line));
            }
        }
    }

    fn add(&mut self, prefix: &[String], ident: &syn::Ident) {
        let line = ident.span().start().line;
        self.0.push(([prefix, &[ident.to_string()]].concat(), line));
    }
}

impl<'ast> Visit<'ast> for Paths {
    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        self.add_use(&item.tree, &[]);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        let segments = path.segments.iter();
        let names: Vec<String> = segments.map(|it| it.ident.to_string()).collect();
        let line = path.segments.first().map(|it| it.ident.span().start().line);
        self.0.push((names, line.unwrap_or(1)));
        visit::visit_path(self, path);
    }
}

/// Правило 9: чужой вид - путь `crate::<компонент>::view::..`. Сам модуль `view` не ввозят: за
/// коротким именем `view::..` чужого вида не узнать.
fn check_status_views(
    path: &str,
    syntax: &syn::File,
    allowed_views: &[(&str, &str, &str)],
    errors: &mut Vec<Finding>,
) {
    let mut paths = Paths::default();
    paths.visit_file(syntax);
    for (names, line) in paths.0 {
        let [root, module, view, rest @ ..] = &names[..] else {
            continue;
        };
        let name = rest.first().map_or("*", String::as_str);
        let is_component = module != "status" && module != "exec";
        let is_foreign = root == "crate" && view == "view" && is_component;
        let is_allowed = (allowed_views.iter()).any(|(it, view, _)| it == module && *view == name);
        if is_foreign && !is_allowed {
            let text = format!("строка состояния читает чужой вид {module}::{name}");
            errors.push(Finding::new(STATUS_VIEWS, path, line, text));
        }
    }
}

/// Правило 10: ошибка или вывод программы не подставлены во фразу.
fn check_raw_text(path: &str, syntax: &syn::File, errors: &mut Vec<Finding>) {
    let mut tokens = Vec::new();
    flatten_tokens(syntax.to_token_stream(), &mut tokens);
    let shown = token_positions(&tokens, &["shown", "("]).map(|index| index + 2);
    let phrases = token_positions(&tokens, &["Phrase", ":", ":"]);
    // За именем варианта - скобка с подстановками.
    let phrases = phrases.filter(|index| tokens.get(index + 4).is_some_and(|(it, _)| it == "("));
    for index in shown.chain(phrases.map(|index| index + 5)) {
        let mut argument = tokens[index..].iter().filter(|(it, _)| it != "&");
        if let Some((name, line)) = argument.next()
            && RAW_NAMES.contains(&name.as_str())
        {
            let text = format!("сырой текст {name} стал словами: ему место в подробностях");
            errors.push(Finding::new(BARE_STRINGS, path, *line, text));
        }
    }
}

/// Есть ли среди лексем `tokens` тип строки.
fn has_string(tokens: impl ToTokens) -> bool {
    let mut flat = Vec::new();
    flatten_tokens(tokens.to_token_stream(), &mut flat);

    flat.iter()
        .any(|(token, _)| token == "String" || token == "str")
}

/// Правило 10: причина во фразе - слова, а не строка.
fn check_reasons(path: &str, syntax: &syn::File, errors: &mut Vec<Finding>) {
    for item in &syntax.items {
        let Item::Enum(item) = item else {
            continue;
        };
        for field in item.variants.iter().flat_map(|variant| &variant.fields) {
            let Some(name) = &field.ident else {
                continue;
            };
            if REASON_FIELDS.contains(&name.to_string().as_str()) && has_string(&field.ty) {
                let line = name.span().start().line;
                let text = format!("причина {name} - строка, а не слова интерфейса");
                errors.push(Finding::new(BARE_STRINGS, path, line, text));
            }
        }
    }
}

/// Правило 10: в словах и сообщениях нет полей-строк.
fn check_words(path: &str, syntax: &syn::File, types: &[&str], errors: &mut Vec<Finding>) {
    let mut check = |fields: &Fields, owner: String| {
        for field in fields.iter().filter(|field| has_string(&field.ty)) {
            let mut tokens = Vec::new();
            flatten_tokens(field.to_token_stream(), &mut tokens);
            let line = tokens.first().map_or(1, |(_, line)| *line);
            let text = format!("в {owner} голая строка");
            errors.push(Finding::new(BARE_STRINGS, path, line, text));
        }
    };
    for item in &syntax.items {
        match item {
            Item::Enum(it) if types.contains(&it.ident.to_string().as_str()) => {
                for variant in &it.variants {
                    check(&variant.fields, format!("{}::{}", it.ident, variant.ident));
                }
            }
            Item::Struct(it) if types.contains(&it.ident.to_string().as_str()) => {
                check(&it.fields, it.ident.to_string());
            }
            _ => {}
        }
    }
}

/// Строки, где собран готовый ряд надписи.
#[derive(Default)]
struct TextItems(Vec<usize>);

impl<'ast> Visit<'ast> for TextItems {
    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if let Expr::Path(function) = &*call.func {
            let names = function.path.segments.iter();
            let names: Vec<String> = names.map(|it| it.ident.to_string()).collect();
            if names.ends_with(&["Item".to_owned(), "Text".to_owned()]) {
                let line = function.path.segments[0].ident.span().start().line;
                self.0.push(line);
            }
        }
        visit::visit_expr_call(self, call);
    }
}

/// Правило 11: ряд надписи кладёт в список только `label.rs`, а поля надписи закрыты - собрать её
/// без рамки нельзя.
fn check_frames(path: &str, syntax: &syn::File, errors: &mut Vec<Finding>) {
    if path == format!("{DRAW}/label.rs") {
        for item in &syntax.items {
            let Item::Struct(item) = item else {
                continue;
            };
            let is_label = item.ident == "Label" || item.ident == "LabelRow";
            let is_open = |field: &&syn::Field| !matches!(field.vis, Visibility::Inherited);
            for field in item.fields.iter().filter(is_open).filter(|_| is_label) {
                let name = field.ident.as_ref();
                let line = name.map_or(1, |name| name.span().start().line);
                let text = format!("открыто поле надписи {}", item.ident);
                errors.push(Finding::new(FRAMES, path, line, text));
            }
        }

        return;
    }
    let mut items = TextItems::default();
    items.visit_file(syntax);
    for line in items.0 {
        errors.push(Finding::new(
            FRAMES,
            path,
            line,
            "надпись собрана без рамки",
        ));
    }
}
