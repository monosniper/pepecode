//! Правила границ `crates/pepe`. Проверяются видимость модулей компонентов, импорты, сброс после
//! паники, состояние без ячеек, разбор сообщений и то, что у каждого действия есть владелец. Граф
//! сообщений и чтений печатается для ревью и ошибок не даёт.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, Fields, ImplItem, Item, Pat, Stmt, Visibility};

use crate::Finding;

const SRC: &str = "crates/pepe/src";

/// Ячейки, разрешённые в модуле компонента: файл, тип, причина.
const ALLOWED_CELLS: &[(&str, &str, &str)] = &[];

pub const RULES: [&str; 13] = [
    "Н1", "Н2", "Н3", "Н4", "Н5", "Н6", "Н7", "Н8", "Н9", "Н10", "Н11", "Н12", "Н13",
];

pub struct Report {
    pub errors: Vec<Finding>,
    /// Связи компонентов: кто кому шлёт сообщения и что читает, а также `must_finish`, `indicator`
    /// и `Invalidation`.
    pub graph: String,
}

struct Source {
    /// Путь от `src`.
    relative_path: String,
    syntax: syn::File,
    tokens: Vec<(String, usize)>,
}

impl Source {
    /// Первый каталог пути; у файла прямо в `src` - пустая строка.
    fn directory(&self) -> &str {
        self.relative_path
            .split_once('/')
            .map_or("", |(directory, _)| directory)
    }

    fn name(&self) -> &str {
        self.relative_path.rsplit('/').next().unwrap_or("")
    }

    fn finding(&self, rule: &'static str, line: usize, text: impl Into<String>) -> Finding {
        Finding::new(rule, &format!("{SRC}/{}", self.relative_path), line, text)
    }
}

/// Тип каждого компонента по имени его каталога.
type Components = BTreeMap<String, String>;

/// Проверяет границы крейта `pepe` и системные имена всех крейтов в дереве репозитория `root`.
pub fn check(root: &Path) -> Result<Report, String> {
    let mut sources = Vec::new();
    load_sources(&root.join(SRC), "", &mut sources)?;
    let components: Components = sources
        .iter()
        .filter(|source| source.name() == "mod.rs")
        .filter_map(|source| {
            Some((
                source.directory().to_owned(),
                component_type(&source.syntax)?,
            ))
        })
        .collect();
    let mut errors = Vec::new();
    for source in &sources {
        if components.contains_key(source.directory()) {
            check_visibility(source, &components, &mut errors);
            check_cells(source, &mut errors);
            check_message_matches(source, &mut errors);
            check_reset(source, &mut errors);
        }
        check_imports(source, &components, &mut errors);
    }
    check_action_owners(&sources, &components, &mut errors);
    crate::system_names::check(root, &mut errors)?;
    crate::surfaces::check(root, &mut errors)?;
    crate::labels::check(root, &mut errors)?;
    crate::git_paths::check(root, &mut errors)?;
    crate::shown_names::check(root, &mut errors)?;
    errors.sort_by(|a, b| (a.rule, &a.file, a.line).cmp(&(b.rule, &b.file, b.line)));
    let graph = graph(&sources, &components);

    Ok(Report { errors, graph })
}

fn load_sources(directory: &Path, prefix: &str, out: &mut Vec<Source>) -> Result<(), String> {
    for path in sorted_entries(directory)? {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let relative_path = format!("{prefix}{name}");
        if path.is_dir() {
            // Весь каталог сценариев - тесты.
            if relative_path != "scenarios" {
                load_sources(&path, &format!("{relative_path}/"), out)?;
            }
        } else if name.ends_with(".rs") {
            let mut syntax = parse(&path, &relative_path)?;
            strip_tests(&mut syntax.items, is_test);
            let mut tokens = Vec::new();
            flatten_tokens(syntax.to_token_stream(), &mut tokens);
            out.push(Source {
                relative_path,
                syntax,
                tokens,
            });
        }
    }

    Ok(())
}

fn parse(path: &Path, relative_path: &str) -> Result<syn::File, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{relative_path}: {error}"))?;

    syn::parse_file(&text).map_err(|error| format!("{relative_path}: {error}"))
}

/// Разбирает все файлы `.rs` каталога `directory`; к их путям спереди дописан `prefix`.
pub(crate) fn read_sources(
    directory: &Path,
    prefix: &str,
    out: &mut Vec<(String, syn::File)>,
) -> Result<(), String> {
    for path in sorted_entries(directory)? {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let relative_path = format!("{prefix}{name}");
        if path.is_dir() {
            read_sources(&path, &format!("{relative_path}/"), out)?;
        } else if name.ends_with(".rs") {
            let syntax = parse(&path, &relative_path)?;
            out.push((relative_path, syntax));
        }
    }

    Ok(())
}

fn sorted_entries(directory: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(directory)
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();

    Ok(paths)
}

pub(crate) fn is_test(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        let text = attribute.to_token_stream().to_string().replace(' ', "");

        text == "#[cfg(test)]" || text == "#[test]"
    })
}

/// Убирает элементы и методы, о чьих атрибутах `is_test` говорит, что они нужны только тестам.
pub(crate) fn strip_tests(items: &mut Vec<Item>, is_test: fn(&[Attribute]) -> bool) {
    items.retain_mut(|item| {
        let attributes = match item {
            Item::Mod(it) => {
                if let Some((_, items)) = &mut it.content {
                    strip_tests(items, is_test);
                }

                &it.attrs
            }
            Item::Fn(it) => &it.attrs,
            Item::Struct(it) => &it.attrs,
            Item::Enum(it) => &it.attrs,
            Item::Use(it) => &it.attrs,
            Item::Const(it) => &it.attrs,
            Item::Static(it) => &it.attrs,
            Item::Impl(it) => {
                it.items.retain(|item| match item {
                    ImplItem::Fn(it) => !is_test(&it.attrs),
                    ImplItem::Const(it) => !is_test(&it.attrs),
                    _ => true,
                });

                &it.attrs
            }
            _ => return true,
        };

        !is_test(attributes)
    });
}

/// Выписывает лексемы подряд с номерами их строк; скобки тоже становятся лексемами.
pub(crate) fn flatten_tokens(stream: TokenStream, out: &mut Vec<(String, usize)>) {
    for token in stream {
        let line = token.span().start().line;
        match token {
            TokenTree::Group(group) => {
                let (opening, closing) = match group.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("", ""),
                };
                out.push((opening.into(), line));
                flatten_tokens(group.stream(), out);
                out.push((closing.into(), line));
            }
            other => out.push((other.to_string(), line)),
        }
    }
}

/// Номера лексем, с которых начинается последовательность `pattern`.
pub(crate) fn token_positions<'a>(
    tokens: &'a [(String, usize)],
    pattern: &'a [&str],
) -> impl Iterator<Item = usize> + 'a {
    let matches_at = move |index: usize| {
        (tokens[index..].iter().zip(pattern)).all(|((token, _), expected)| token == expected)
    };

    (0..(tokens.len() + 1).saturating_sub(pattern.len())).filter(move |&index| matches_at(index))
}

/// Тип, которому файл реализует `Component`.
fn component_type(syntax: &syn::File) -> Option<String> {
    syntax.items.iter().find_map(|item| match item {
        Item::Impl(it) if implements(it, "Component") => Some(self_type_name(it)),
        _ => None,
    })
}

fn implements(item: &syn::ItemImpl, name: &str) -> bool {
    let trait_name = item
        .trait_
        .as_ref()
        .and_then(|trait_reference| trait_reference.0.segments.last());

    trait_name.is_some_and(|segment| segment.ident == name)
}

fn self_type_name(item: &syn::ItemImpl) -> String {
    item.self_ty.to_token_stream().to_string()
}

/// Видно ли объявление снаружи файла. В `mod.rs` компонента (`is_component_root`) `super` - это
/// весь крейт.
fn is_visible_outside(visibility: &Visibility, is_component_root: bool) -> bool {
    match visibility {
        Visibility::Inherited => false,
        Visibility::Public(_) => true,
        Visibility::Restricted(restricted) => {
            is_component_root || !restricted.path.is_ident("super")
        }
    }
}

/// Правило 1: наружу из компонента видны только `msg.rs`, `view.rs`, тип компонента и его
/// конструктор. В `view.rs` нет `&mut`, кроме `&mut TrackingReader`, через который читают.
fn check_visibility(source: &Source, components: &Components, errors: &mut Vec<Finding>) {
    if source.name() == "view.rs" {
        let token_at = |index: usize| source.tokens.get(index).map_or("", |(token, _)| token);
        for index in token_positions(&source.tokens, &["&"]) {
            // В `&'a mut` между `&` и `mut` стоят две лексемы: апостроф и имя.
            let mut_index = if token_at(index + 1) == "'" {
                index + 3
            } else {
                index + 1
            };
            if token_at(mut_index) == "mut" && token_at(mut_index + 1) != "TrackingReader" {
                errors.push(source.finding("Н1", source.tokens[index].1, "&mut в view.rs"));
            }
        }
    }
    if ["msg.rs", "view.rs"].contains(&source.name()) {
        return;
    }
    let is_component_root = source.relative_path == format!("{}/mod.rs", source.directory());
    let owner = components
        .get(source.directory())
        .cloned()
        .unwrap_or_default();
    let mut report_visible = |visibility: &Visibility, is_allowed: bool, item_name: String| {
        if is_visible_outside(visibility, is_component_root) && !is_allowed {
            let line = visibility.span().start().line;
            errors.push(source.finding("Н1", line, format!("открыто наружу: {item_name}")));
        }
    };
    for item in &source.syntax.items {
        match item {
            Item::Mod(it) => {
                let is_allowed = is_component_root && (it.ident == "msg" || it.ident == "view");
                report_visible(&it.vis, is_allowed, format!("mod {}", it.ident));
            }
            Item::Struct(it) => {
                let is_allowed = is_component_root && it.ident == owner;
                report_visible(&it.vis, is_allowed, format!("struct {}", it.ident));
                let fields = match &it.fields {
                    Fields::Named(fields) => fields.named.iter().collect::<Vec<_>>(),
                    Fields::Unnamed(fields) => fields.unnamed.iter().collect(),
                    Fields::Unit => Vec::new(),
                };
                for field in fields {
                    report_visible(&field.vis, false, format!("поле {}", it.ident));
                }
            }
            Item::Impl(block) if block.trait_.is_none() => {
                for item in &block.items {
                    let (visibility, name) = match item {
                        ImplItem::Fn(it) => (&it.vis, it.sig.ident.to_string()),
                        ImplItem::Const(it) => (&it.vis, it.ident.to_string()),
                        _ => continue,
                    };
                    let is_allowed =
                        is_component_root && self_type_name(block) == owner && name == "new";
                    report_visible(
                        visibility,
                        is_allowed,
                        format!("{}::{name}", self_type_name(block)),
                    );
                }
            }
            Item::Fn(it) => report_visible(&it.vis, false, format!("fn {}", it.sig.ident)),
            Item::Enum(it) => report_visible(&it.vis, false, format!("enum {}", it.ident)),
            Item::Const(it) => report_visible(&it.vis, false, format!("const {}", it.ident)),
            Item::Static(it) => report_visible(&it.vis, false, format!("static {}", it.ident)),
            Item::Type(it) => report_visible(&it.vis, false, format!("type {}", it.ident)),
            Item::Trait(it) => report_visible(&it.vis, false, format!("trait {}", it.ident)),
            Item::Use(it) => report_visible(&it.vis, false, "use".into()),
            _ => {}
        }
    }
}

/// Модули, названные после `crate::` и `super::`: имя и номер строки.
fn imported_modules(source: &Source) -> Vec<(String, usize)> {
    let tokens = &source.tokens;
    let mut modules = Vec::new();
    let roots = ["crate", "super"];
    for index in (roots.iter())
        .flat_map(|root| token_positions(tokens, &[root, ":", ":"]).collect::<Vec<_>>())
    {
        let Some((first_token, line)) = tokens.get(index + 3) else {
            continue;
        };
        if first_token != "{" {
            modules.push((first_token.clone(), *line));
            continue;
        }
        let (mut depth, mut is_item_start) = (0, false);
        for (token, line) in &tokens[index + 3..] {
            match token.as_str() {
                "{" => (depth, is_item_start) = (depth + 1, true),
                "}" => depth -= 1,
                "," => is_item_start = true,
                _ if std::mem::take(&mut is_item_start) && depth == 1 => {
                    modules.push((token.clone(), *line));
                }
                _ => {}
            }
            if depth == 0 {
                break;
            }
        }
    }

    modules
}

/// Правило 2: `exec/`, `system/` и `widget/` не импортируют компоненты; их список держит
/// `registry.rs`.
fn check_imports(source: &Source, components: &Components, errors: &mut Vec<Finding>) {
    if !["exec", "system", "widget"].contains(&source.directory()) {
        return;
    }
    for (name, line) in imported_modules(source) {
        if components.contains_key(&name) {
            errors.push(source.finding("Н2", line, format!("импорт компонента {name}")));
        }
    }
}

/// Правило 4: в состоянии компонента нет ячеек и статиков.
fn check_cells(source: &Source, errors: &mut Vec<Finding>) {
    const CELL_TYPES: &[&str] = &[
        "Cell",
        "RefCell",
        "OnceCell",
        "LazyCell",
        "UnsafeCell",
        "Mutex",
        "RwLock",
        "OnceLock",
        "LazyLock",
        "static",
    ];
    for (index, (token, line)) in source.tokens.iter().enumerate() {
        let is_lifetime = index > 0 && source.tokens[index - 1].0 == "'";
        let is_cell = CELL_TYPES.contains(&token.as_str()) || token.starts_with("Atomic");
        let is_allowed =
            |(file, name, _): &(&str, &str, &str)| *file == source.relative_path && name == token;
        if is_cell && !is_lifetime && !ALLOWED_CELLS.iter().any(is_allowed) {
            errors.push(source.finding("Н4", *line, format!("{token} в модуле компонента")));
        }
    }
}

/// Правило 5: сообщения разбираются поимённо, без `_`.
fn check_message_matches(source: &Source, errors: &mut Vec<Finding>) {
    let mut report_wildcards = |signature: &syn::Signature, block: &syn::Block, owner| {
        for line in WildcardFinder::find_lines(signature, block, owner) {
            let text = format!("сообщения в {} разобраны не поимённо", signature.ident);
            errors.push(source.finding("Н5", line, text));
        }
    };
    for item in &source.syntax.items {
        match item {
            Item::Fn(it) => report_wildcards(&it.sig, &it.block, MessageShape::Other),
            Item::Impl(it) => {
                let owner = type_shape(&it.self_ty);
                for item in &it.items {
                    if let ImplItem::Fn(it) = item {
                        report_wildcards(&it.sig, &it.block, owner.clone());
                    }
                }
            }
            _ => {}
        }
    }
}

/// Правило 3: сброс после паники пересобирает состояние целиком: `reset_after_panic` начинается
/// с `*self = Self { .., ..Self::default() }`.
fn check_reset(source: &Source, errors: &mut Vec<Finding>) {
    for item in &source.syntax.items {
        let Item::Impl(item) = item else {
            continue;
        };
        if !implements(item, "Component") {
            continue;
        }
        for item in &item.items {
            let ImplItem::Fn(method) = item else {
                continue;
            };
            let line = method.sig.ident.span().start().line;
            if method.sig.ident == "reset_after_panic" && !is_full_reset(method.block.stmts.first())
            {
                let text = "сброс начинается не с `*self = Self { .., ..Self::default() }`";
                errors.push(source.finding("Н3", line, text));
            }
        }
    }
}

/// Имеет ли инструкция вид `*self = X { .. }` или `*self = X::default()`.
fn is_full_reset(first_statement: Option<&Stmt>) -> bool {
    let Some(Stmt::Expr(Expr::Assign(assignment), _)) = first_statement else {
        return false;
    };
    if assignment
        .left
        .to_token_stream()
        .to_string()
        .replace(' ', "")
        != "*self"
    {
        return false;
    }
    let is_default_call = |expr: &Expr| {
        let text = expr.to_token_stream().to_string().replace(' ', "");

        text.ends_with("::default()")
    };
    match &*assignment.right {
        // Если `..` нет, перечислены все поля: иначе код не соберётся.
        Expr::Struct(literal) => literal
            .rest
            .as_ref()
            .is_none_or(|rest| is_default_call(rest)),
        value => is_default_call(value),
    }
}

/// Есть ли в выражении сообщение и где именно.
#[derive(Clone)]
enum MessageShape {
    Other,
    Msg,
    Tuple(Vec<MessageShape>),
}

impl MessageShape {
    fn has_message(&self) -> bool {
        match self {
            MessageShape::Other => false,
            MessageShape::Msg => true,
            MessageShape::Tuple(items) => items.iter().any(MessageShape::has_message),
        }
    }
}

/// Подходит ли образец сообщению, не называя его варианта.
fn ignores_message(pattern: &Pat, shape: &MessageShape) -> bool {
    if !shape.has_message() {
        return false;
    }
    match pattern {
        Pat::Wild(_) | Pat::Rest(_) => true,
        Pat::Ident(it) => {
            (it.subpat.as_ref()).is_none_or(|(_, pattern)| ignores_message(pattern, shape))
        }
        Pat::Or(it) => it
            .cases
            .iter()
            .any(|pattern| ignores_message(pattern, shape)),
        Pat::Paren(it) => ignores_message(&it.pat, shape),
        Pat::Reference(it) => ignores_message(&it.pat, shape),
        Pat::Tuple(it) => {
            let MessageShape::Tuple(shapes) = shape else {
                return false;
            };
            let (front, back) = around_rest(&it.elems);
            let hidden_shapes = front.len()..shapes.len().saturating_sub(back.len());
            let front = front.iter().zip(shapes);
            let back = back.iter().rev().zip(shapes.iter().rev());

            (front.chain(back)).any(|(pattern, shape)| ignores_message(pattern, shape))
                || shapes[hidden_shapes].iter().any(MessageShape::has_message)
        }
        _ => false,
    }
}

/// Находит в функции строки, где её сообщение разобрано с пропуском вариантов. Сообщением считается
/// имя типа `..Msg`, как бы оно ни называлось: аргумент, `self` или переменная с названным типом.
#[derive(Default)]
struct WildcardFinder {
    names: BTreeMap<String, MessageShape>,
    lines: Vec<usize>,
}

impl WildcardFinder {
    /// `owner` - тип, методу которого принадлежит функция.
    fn find_lines(
        signature: &syn::Signature,
        block: &syn::Block,
        owner: MessageShape,
    ) -> Vec<usize> {
        let mut finder = WildcardFinder::default();
        finder.visit_function(signature, block, owner);

        finder.lines
    }

    /// Разбирает функцию: имена вокруг неё в ней не видны, а её аргументы не видны снаружи.
    fn visit_function(
        &mut self,
        signature: &syn::Signature,
        block: &syn::Block,
        owner: MessageShape,
    ) {
        let outer_names = std::mem::take(&mut self.names);
        for input in &signature.inputs {
            match input {
                syn::FnArg::Typed(argument) => {
                    let shape = match is_self_type(&argument.ty) {
                        true => owner.clone(),
                        false => type_shape(&argument.ty),
                    };
                    self.bind(&argument.pat, shape);
                }
                syn::FnArg::Receiver(_) => {
                    self.names.insert("self".into(), owner.clone());
                }
            }
        }
        self.visit_block(block);
        self.names = outer_names;
    }

    fn shape(&self, expression: &Expr) -> MessageShape {
        match expression {
            Expr::Path(it) => {
                let name = it.path.get_ident().map(ToString::to_string);
                let shape = name.and_then(|name| self.names.get(&name));

                shape.cloned().unwrap_or(MessageShape::Other)
            }
            Expr::Tuple(it) => {
                MessageShape::Tuple(it.elems.iter().map(|it| self.shape(it)).collect())
            }
            Expr::Field(it) => match (self.shape(&it.base), &it.member) {
                (MessageShape::Tuple(shapes), syn::Member::Unnamed(field)) => (shapes.into_iter())
                    .nth(field.index as usize)
                    .unwrap_or(MessageShape::Other),
                _ => MessageShape::Other,
            },
            Expr::Paren(it) => self.shape(&it.expr),
            Expr::Reference(it) => self.shape(&it.expr),
            Expr::Unary(it) if matches!(it.op, syn::UnOp::Deref(_)) => self.shape(&it.expr),
            Expr::MethodCall(it) if it.method == "clone" => self.shape(&it.receiver),
            _ => MessageShape::Other,
        }
    }

    fn bind(&mut self, pattern: &Pat, shape: MessageShape) {
        match (pattern, shape) {
            (Pat::Ident(it), shape) => {
                if let Some((_, pattern)) = &it.subpat {
                    self.bind(pattern, shape.clone());
                }
                self.names.insert(it.ident.to_string(), shape);
            }
            (Pat::Paren(it), shape) => self.bind(&it.pat, shape),
            (Pat::Reference(it), shape) => self.bind(&it.pat, shape),
            (Pat::Type(it), shape) => match type_shape(&it.ty) {
                named_shape if named_shape.has_message() => self.bind(&it.pat, named_shape),
                _ => self.bind(&it.pat, shape),
            },
            (Pat::Tuple(it), MessageShape::Tuple(shapes)) => {
                let (front, back) = around_rest(&it.elems);
                let front = front.into_iter().zip(&shapes);
                let back = back.into_iter().rev().zip(shapes.iter().rev());
                for (pattern, shape) in front.chain(back) {
                    self.bind(pattern, shape.clone());
                }
            }
            (pattern, _) => self.shadow(pattern),
        }
    }

    /// Имена образца `pattern` названы заново: прежних сообщений за ними нет.
    fn shadow(&mut self, pattern: &Pat) {
        let mut pattern_names = PatternNames::default();
        pattern_names.visit_pat(pattern);
        let shadowed = pattern_names.0.into_iter();
        self.names
            .extend(shadowed.map(|name| (name, MessageShape::Other)));
    }

    /// Разбирает `visit` и забывает имена, которые в нём появились.
    fn scoped(&mut self, visit: impl FnOnce(&mut Self)) {
        let names = self.names.clone();
        visit(self);
        self.names = names;
    }
}

/// Указатели, сквозь которые сообщение разбирают так же, как само.
const POINTERS: [&str; 3] = ["Box", "Rc", "Arc"];

/// `Self` или ссылка на него: тип, методу которого принадлежит функция.
fn is_self_type(value_type: &syn::Type) -> bool {
    match value_type {
        syn::Type::Reference(it) => is_self_type(&it.elem),
        syn::Type::Paren(it) => is_self_type(&it.elem),
        syn::Type::Path(it) => it.path.is_ident("Self"),
        _ => false,
    }
}

/// Есть ли сообщение в значении типа `value_type`: это `..Msg`, ссылка или указатель на него либо
/// кортеж с ним.
fn type_shape(value_type: &syn::Type) -> MessageShape {
    match value_type {
        syn::Type::Reference(it) => type_shape(&it.elem),
        syn::Type::Paren(it) => type_shape(&it.elem),
        syn::Type::Tuple(it) => MessageShape::Tuple(it.elems.iter().map(type_shape).collect()),
        syn::Type::Path(it) => match it.path.segments.last() {
            Some(segment) if segment.ident.to_string().ends_with("Msg") => MessageShape::Msg,
            Some(segment) if POINTERS.iter().any(|name| segment.ident == name) => {
                match &segment.arguments {
                    syn::PathArguments::AngleBracketed(it) => match it.args.first() {
                        Some(syn::GenericArgument::Type(it)) => type_shape(it),
                        _ => MessageShape::Other,
                    },
                    _ => MessageShape::Other,
                }
            }
            _ => MessageShape::Other,
        },
        _ => MessageShape::Other,
    }
}

/// Образцы кортежа до `..` и после; без `..` все стоят до.
fn around_rest(patterns: &Punctuated<Pat, syn::Token![,]>) -> (Vec<&Pat>, Vec<&Pat>) {
    let mut front: Vec<&Pat> = patterns.iter().collect();
    let rest_index = front.iter().position(|it| matches!(it, Pat::Rest(_)));
    let back = front.split_off(rest_index.unwrap_or(front.len()));

    (front, back.into_iter().skip(1).collect())
}

/// Аргументы `matches!`: значение, образец и условие после `if`.
struct MatchesArguments {
    value: Expr,
    pattern: Pat,
    guard: Option<Expr>,
}

impl syn::parse::Parse for MatchesArguments {
    fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
        let value = input.parse()?;
        input.parse::<syn::Token![,]>()?;
        let pattern = Pat::parse_multi_with_leading_vert(input)?;
        let guard = match input.parse::<Option<syn::Token![if]>>()? {
            Some(_) => Some(input.parse()?),
            None => None,
        };
        input.parse::<Option<syn::Token![,]>>()?;

        Ok(Self {
            value,
            pattern,
            guard,
        })
    }
}

/// Имена, которые вводит образец.
#[derive(Default)]
struct PatternNames(Vec<String>);

impl<'ast> Visit<'ast> for PatternNames {
    fn visit_pat_ident(&mut self, pattern: &'ast syn::PatIdent) {
        self.0.push(pattern.ident.to_string());
        visit::visit_pat_ident(self, pattern);
    }
}

impl<'ast> Visit<'ast> for WildcardFinder {
    fn visit_block(&mut self, block: &'ast syn::Block) {
        self.scoped(|finder| visit::visit_block(finder, block));
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        self.scoped(|finder| {
            finder.shadow(&arm.pat);
            visit::visit_arm(finder, arm);
        });
    }

    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        self.scoped(|finder| {
            for input in &closure.inputs {
                match input {
                    Pat::Type(argument) => finder.bind(&argument.pat, type_shape(&argument.ty)),
                    input => finder.shadow(input),
                }
            }
            visit::visit_expr_closure(finder, closure);
        });
    }

    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        self.visit_function(&function.sig, &function.block, MessageShape::Other);
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        let owner = type_shape(&item.self_ty);
        for item in &item.items {
            match item {
                ImplItem::Fn(it) => self.visit_function(&it.sig, &it.block, owner.clone()),
                item => self.visit_impl_item(item),
            }
        }
    }

    fn visit_expr_for_loop(&mut self, expression: &'ast syn::ExprForLoop) {
        self.visit_expr(&expression.expr);
        self.scoped(|finder| {
            finder.shadow(&expression.pat);
            finder.visit_block(&expression.body);
        });
    }

    fn visit_expr_if(&mut self, expression: &'ast syn::ExprIf) {
        self.scoped(|finder| {
            finder.visit_expr(&expression.cond);
            finder.visit_block(&expression.then_branch);
        });
        if let Some((_, otherwise)) = &expression.else_branch {
            self.visit_expr(otherwise);
        }
    }

    fn visit_expr_while(&mut self, expression: &'ast syn::ExprWhile) {
        self.scoped(|finder| visit::visit_expr_while(finder, expression));
    }

    /// `matches!(msg, ..)` - тот же `if let`: остальных вариантов он не называет. У прочих макросов
    /// разбираются аргументы, если это выражения через запятую.
    fn visit_macro(&mut self, call: &'ast syn::Macro) {
        // Разобранное живёт только здесь, а обход хранит лишь имена и строки.
        let mut finder = WildcardFinder {
            names: self.names.clone(),
            lines: Vec::new(),
        };
        let is_matches = (call.path.segments.last()).is_some_and(|it| it.ident == "matches");
        if is_matches {
            if let Ok(call_arguments) = call.parse_body::<MatchesArguments>() {
                if self.shape(&call_arguments.value).has_message() {
                    self.lines.push(call.path.span().start().line);
                }
                finder.visit_expr(&call_arguments.value);
                finder.shadow(&call_arguments.pattern);
                if let Some(guard) = &call_arguments.guard {
                    finder.visit_expr(guard);
                }
            } else {
                // Не разобран - значит, не проверен.
                self.lines.push(call.path.span().start().line);
            }
        } else {
            let arguments = Punctuated::<Expr, syn::Token![,]>::parse_terminated;
            if let Ok(arguments) = call.parse_body_with(arguments) {
                arguments.iter().for_each(|it| finder.visit_expr(it));
            }
        }
        self.lines.append(&mut finder.lines);
    }

    fn visit_expr_match(&mut self, expression: &'ast syn::ExprMatch) {
        let shape = self.shape(&expression.expr);
        let arms = expression
            .arms
            .iter()
            .filter(|arm| ignores_message(&arm.pat, &shape));
        self.lines
            .extend(arms.map(|arm| arm.pat.span().start().line));
        visit::visit_expr_match(self, expression);
    }

    fn visit_expr_let(&mut self, expression: &'ast syn::ExprLet) {
        if self.shape(&expression.expr).has_message() {
            self.lines.push(expression.span().start().line);
        }
        visit::visit_expr_let(self, expression);
        self.shadow(&expression.pat);
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        visit::visit_local(self, local);
        let Some(initializer) = &local.init else {
            return self.shadow(&local.pat);
        };
        let shape = self.shape(&initializer.expr);
        if initializer.diverge.is_some() && shape.has_message() {
            self.lines.push(local.span().start().line);
        }
        self.bind(&local.pat, shape);
    }
}

/// Действия `Action::X`, у которых есть владелец.
#[derive(Default)]
struct HandledActions(BTreeSet<String>);

impl HandledActions {
    fn add(&mut self, path: &syn::Path) {
        let names: Vec<String> = path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        if let [.., type_name, name] = names.as_slice()
            && type_name == "Action"
        {
            self.0.insert(name.clone());
        }
    }

    fn pattern(&mut self, pattern: &Pat) {
        match pattern {
            Pat::Path(it) => self.add(&it.path),
            Pat::TupleStruct(it) => self.add(&it.path),
            Pat::Struct(it) => self.add(&it.path),
            Pat::Or(it) => it.cases.iter().for_each(|it| self.pattern(it)),
            Pat::Paren(it) => self.pattern(&it.pat),
            Pat::Reference(it) => self.pattern(&it.pat),
            Pat::Ident(it) => {
                if let Some((_, pattern)) = &it.subpat {
                    self.pattern(pattern);
                }
            }
            _ => {}
        }
    }
}

/// Поля, в которых область называет свои действия: `actions` - действия клавиш, `menu_action` - меню
/// места.
const ACTION_FIELDS: [&str; 2] = ["actions", "menu_action"];

/// Действия, которые берут области одного файла. Массив бывает и постоянной, на которую ссылается
/// поле.
#[derive(Default)]
struct AreaActions {
    /// Действия и имена постоянных в полях областей.
    used: Vec<syn::Path>,
    constants: BTreeMap<String, Vec<syn::Path>>,
}

impl AreaActions {
    fn add_to(mut self, handled: &mut HandledActions) {
        while let Some(path) = self.used.pop() {
            let name = path.segments.last().map(|it| it.ident.to_string());
            let constant = name.and_then(|it| self.constants.remove(&it));
            match constant {
                Some(paths) => self.used.extend(paths),
                None => handled.add(&path),
            }
        }
    }
}

impl<'ast> Visit<'ast> for AreaActions {
    fn visit_field_value(&mut self, field: &'ast syn::FieldValue) {
        let is_actions = matches!(&field.member, syn::Member::Named(name)
            if ACTION_FIELDS.iter().any(|field| name == field));
        if is_actions {
            self.used.extend(paths(&field.expr));
        }
        visit::visit_field_value(self, field);
    }

    fn visit_item_const(&mut self, constant: &'ast syn::ItemConst) {
        (self.constants).insert(constant.ident.to_string(), paths(&constant.expr));
        visit::visit_item_const(self, constant);
    }

    fn visit_impl_item_const(&mut self, constant: &'ast syn::ImplItemConst) {
        (self.constants).insert(constant.ident.to_string(), paths(&constant.expr));
        visit::visit_impl_item_const(self, constant);
    }
}

/// Все пути выражения `expression`.
fn paths(expression: &Expr) -> Vec<syn::Path> {
    struct Paths(Vec<syn::Path>);

    impl<'ast> Visit<'ast> for Paths {
        fn visit_expr_path(&mut self, path: &'ast syn::ExprPath) {
            self.0.push(path.path.clone());
        }

        /// Аргументы макроса через запятую, как у `vec!`.
        fn visit_macro(&mut self, call: &'ast syn::Macro) {
            let arguments = Punctuated::<Expr, syn::Token![,]>::parse_terminated;
            if let Ok(arguments) = call.parse_body_with(arguments) {
                self.0.extend(arguments.iter().flat_map(paths));
            }
        }
    }

    let mut paths = Paths(Vec::new());
    paths.visit_expr(expression);

    paths.0
}

/// Действия, названные образцами `match` в таблице обработчиков по умолчанию. Ветка, которая даёт
/// `None`, - отказ, а не обработчик.
struct DefaultHandlers<'a>(&'a mut HandledActions);

impl<'ast> Visit<'ast> for DefaultHandlers<'_> {
    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        if !is_none(&arm.body) {
            self.0.pattern(&arm.pat);
        }
        visit::visit_arm(self, arm);
    }
}

/// `None`, `return None` или блок, который ими кончается.
fn is_none(expression: &Expr) -> bool {
    match expression {
        Expr::Path(it) => it.path.is_ident("None"),
        Expr::Paren(it) => is_none(&it.expr),
        Expr::Return(it) => it.expr.as_ref().is_some_and(|value| is_none(value)),
        Expr::Block(it) => match it.block.stmts.as_slice() {
            [.., Stmt::Expr(value, _)] => is_none(value),
            _ => false,
        },
        _ => false,
    }
}

/// Правило 6: у каждого действия есть область, которая его берёт, или обработчик по умолчанию.
fn check_action_owners(sources: &[Source], components: &Components, errors: &mut Vec<Finding>) {
    let mut handled = HandledActions::default();
    for source in sources {
        if components.contains_key(source.directory()) {
            let mut area_actions = AreaActions::default();
            area_actions.visit_file(&source.syntax);
            area_actions.add_to(&mut handled);
        }
        for item in &source.syntax.items {
            if let Item::Fn(function) = item
                && source.relative_path == "registry.rs"
                && function.sig.ident == "default_handler"
            {
                DefaultHandlers(&mut handled).visit_block(&function.block);
            }
        }
    }
    let mut is_found = false;
    for source in sources.iter().filter(|source| source.directory() == "exec") {
        for item in &source.syntax.items {
            let Item::Enum(actions) = item else {
                continue;
            };
            if actions.ident != "Action" {
                continue;
            }
            is_found = true;
            let is_unhandled =
                |variant: &&syn::Variant| !handled.0.contains(&variant.ident.to_string());
            for variant in actions.variants.iter().filter(is_unhandled) {
                let line = variant.ident.span().start().line;
                let text = format!(
                    "у Action::{} нет ни области, ни обработчика по умолчанию",
                    variant.ident
                );
                errors.push(source.finding("Н6", line, text));
            }
        }
    }
    if !is_found {
        let text = "перечисление Action не найдено: владельцев действий не проверить";
        errors.push(Finding::new("Н6", &format!("{SRC}/exec"), 0, text));
    }
}

/// Граф связей для ревью: каждая связь на своей строке.
fn graph(sources: &[Source], components: &Components) -> String {
    let mut lines = BTreeSet::new();
    let owners = owners(sources, components);
    for source in sources {
        let Some(name) = components.get(source.directory()) else {
            continue;
        };
        let tokens = &source.tokens;
        let token_at = |index: usize| tokens.get(index).map_or("", |(token, _)| token);
        // Последнее имя пути, который начинается с `index`.
        let path_end = |mut index: usize| {
            while token_at(index + 1) == ":" && token_at(index + 2) == ":" {
                index += 3;
            }

            token_at(index)
        };
        for index in 0..tokens.len() {
            let is_path = token_at(index + 1) == ":" && token_at(index + 2) == ":";
            let is_generic = is_path && token_at(index + 3) == "<";
            let message_owner = owners
                .get(token_at(index))
                .filter(|message_owner| is_path && *message_owner != name);
            let relation = match token_at(index) {
                _ if message_owner.is_some() => {
                    format!("шлёт {}", message_owner.map_or("", |it| it))
                }
                "ask" if is_generic => format!("спрашивает {}", path_end(index + 4)),
                "read" | "ids" | "version" if is_generic => {
                    format!("читает {}", path_end(index + 4))
                }
                "place" if token_at(index + 1) == "(" => "читает Place".into(),
                "ViewTypeId" if is_path => format!("следит за {}", token_at(index + 3)),
                "Invalidation" if is_path => format!("Invalidation::{}", token_at(index + 3)),
                "Writes" => "must_finish: очередь Writes".into(),
                it @ ("must_finish" | "indicator") if token_at(index + 1) == "(" => it.to_owned(),
                _ => continue,
            };
            lines.insert(format!("{name} {relation}\n"));
        }
    }

    lines.into_iter().collect()
}

/// Компонент, которому принадлежит каждый тип сообщений.
fn owners(sources: &[Source], components: &Components) -> BTreeMap<String, String> {
    let mut owners = BTreeMap::new();
    for source in sources.iter().filter(|source| source.name() == "msg.rs") {
        for item in &source.syntax.items {
            if let Item::Enum(messages) = item
                && messages.ident.to_string().ends_with("Msg")
                && let Some(name) = components.get(source.directory())
            {
                owners.insert(messages.ident.to_string(), name.clone());
            }
        }
    }

    owners
}
