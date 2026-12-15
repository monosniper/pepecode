//! `pepe-arch next [каталог]` - границы `crates/next`: видимость модулей компонентов, импорты, вид
//! сброса, состояние без ячеек, разбор сообщений, владелец каждого действия. Граф сообщений и
//! чтений печатается для ревью и ошибкой не бывает.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::ToTokens;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, Fields, ImplItem, Item, Pat, Stmt, Visibility};

use crate::Finding;

const SRC: &str = "crates/next/src";

/// Ячейки, которым можно лежать в модуле компонента: файл, тип, причина.
const CELLS: &[(&str, &str, &str)] = &[];

pub const NS: [&str; 6] = ["Н1", "Н2", "Н3", "Н4", "Н5", "Н6"];

pub struct Report {
    pub errors: Vec<Finding>,
    /// Кто кому шлёт, кто что читает, `keep`, `sign`, `Touch`.
    pub graph: String,
}

struct Source {
    /// Путь от `src`.
    local: String,
    syntax: syn::File,
    tokens: Vec<(String, usize)>,
}

impl Source {
    /// Первый каталог пути.
    fn dir(&self) -> &str {
        self.local.split_once('/').map_or("", |(dir, _)| dir)
    }

    fn name(&self) -> &str {
        self.local.rsplit('/').next().unwrap_or("")
    }

    fn finding(&self, k: &'static str, line: usize, text: impl Into<String>) -> Finding {
        Finding::new(k, &format!("{SRC}/{}", self.local), line, text)
    }
}

/// Компонент: каталог и тип.
type Components = BTreeMap<String, String>;

/// Проверка дерева `root`.
pub fn check(root: &Path) -> Result<Report, String> {
    let mut sources = Vec::new();
    load(&root.join(SRC), "", &mut sources)?;
    let components: Components = sources
        .iter()
        .filter(|source| source.name() == "mod.rs")
        .filter_map(|source| Some((source.dir().to_owned(), component(&source.syntax)?)))
        .collect();
    let mut errors = Vec::new();
    for source in &sources {
        if components.contains_key(source.dir()) {
            visibility(source, &components, &mut errors);
            cells(source, &mut errors);
            calls(source, &mut errors);
        }
        imports(source, &components, &mut errors);
    }
    strangers(root, &mut errors);
    acts(&sources, &components, &mut errors);
    errors.sort_by(|a, b| (a.k, &a.file, a.line).cmp(&(b.k, &b.file, b.line)));
    let graph = graph(&sources, &components);

    Ok(Report { errors, graph })
}

fn load(dir: &Path, prefix: &str, out: &mut Vec<Source>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let local = format!("{prefix}{name}");
        if path.is_dir() {
            // Сценарии - тесты целиком.
            if local != "scenarios" {
                load(&path, &format!("{local}/"), out)?;
            }
        } else if name.ends_with(".rs") {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{local}: {e}"))?;
            let mut syntax = syn::parse_file(&text).map_err(|e| format!("{local}: {e}"))?;
            untested(&mut syntax.items);
            let mut tokens = Vec::new();
            flat(syntax.to_token_stream(), &mut tokens);
            out.push(Source {
                local,
                syntax,
                tokens,
            });
        }
    }

    Ok(())
}

fn is_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        let text = attr.to_token_stream().to_string().replace(' ', "");

        text == "#[cfg(test)]" || text == "#[test]"
    })
}

/// Убирает элементы и методы под `#[cfg(test)]`.
fn untested(items: &mut Vec<Item>) {
    items.retain_mut(|item| {
        let attrs = match item {
            Item::Mod(it) => &it.attrs,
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

        !is_test(attrs)
    });
}

/// Лексемы подряд, скобки - тоже лексемы.
fn flat(stream: TokenStream, out: &mut Vec<(String, usize)>) {
    for token in stream {
        let line = token.span().start().line;
        match token {
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("", ""),
                };
                out.push((open.into(), line));
                flat(group.stream(), out);
                out.push((close.into(), line));
            }
            other => out.push((other.to_string(), line)),
        }
    }
}

/// Места последовательности лексем `what`.
fn places<'a>(tokens: &'a [(String, usize)], what: &'a [&str]) -> impl Iterator<Item = usize> + 'a {
    let is = move |at: usize| (tokens[at..].iter().zip(what)).all(|((token, _), it)| token == it);

    (0..(tokens.len() + 1).saturating_sub(what.len())).filter(move |&at| is(at))
}

/// Тип, которому файл реализует `Component`.
fn component(syntax: &syn::File) -> Option<String> {
    syntax.items.iter().find_map(|item| match item {
        Item::Impl(it) if implements(it, "Component") => Some(of(it)),
        _ => None,
    })
}

fn implements(item: &syn::ItemImpl, name: &str) -> bool {
    let of = item.trait_.as_ref().and_then(|it| it.0.segments.last());

    of.is_some_and(|segment| segment.ident == name)
}

fn of(item: &syn::ItemImpl) -> String {
    item.self_ty.to_token_stream().to_string()
}

/// Видно ли снаружи файла; у `mod.rs` компонента `super` - весь крейт.
fn open(visibility: &Visibility, top: bool) -> bool {
    match visibility {
        Visibility::Inherited => false,
        Visibility::Public(_) => true,
        Visibility::Restricted(it) => top || !it.path.is_ident("super"),
    }
}

/// Н1: наружу - `msg.rs`, `view.rs`, тип компонента с конструктором; в `view.rs` нет `&mut`, кроме
/// чтения `&mut Reader`.
fn visibility(source: &Source, components: &Components, errors: &mut Vec<Finding>) {
    if source.name() == "view.rs" {
        for at in places(&source.tokens, &["&", "mut"]) {
            if source
                .tokens
                .get(at + 2)
                .is_none_or(|(it, _)| it != "Reader")
            {
                errors.push(source.finding("Н1", source.tokens[at].1, "&mut в view.rs"));
            }
        }
    }
    if ["msg.rs", "view.rs"].contains(&source.name()) {
        return;
    }
    let top = source.local == format!("{}/mod.rs", source.dir());
    let owner = components.get(source.dir()).cloned().unwrap_or_default();
    let mut found = |visibility: &Visibility, allowed: bool, what: String| {
        if open(visibility, top) && !allowed {
            let line = visibility.span().start().line;
            errors.push(source.finding("Н1", line, format!("открыто наружу: {what}")));
        }
    };
    for item in &source.syntax.items {
        match item {
            Item::Mod(it) => {
                let allowed = top && (it.ident == "msg" || it.ident == "view");
                found(&it.vis, allowed, format!("mod {}", it.ident));
            }
            Item::Struct(it) => {
                let allowed = top && it.ident == owner;
                found(&it.vis, allowed, format!("struct {}", it.ident));
                let fields = match &it.fields {
                    Fields::Named(fields) => fields.named.iter().collect::<Vec<_>>(),
                    Fields::Unnamed(fields) => fields.unnamed.iter().collect(),
                    Fields::Unit => Vec::new(),
                };
                for field in fields {
                    found(&field.vis, false, format!("поле {}", it.ident));
                }
            }
            Item::Impl(block) if block.trait_.is_none() => {
                for item in &block.items {
                    let (visibility, name) = match item {
                        ImplItem::Fn(it) => (&it.vis, it.sig.ident.to_string()),
                        ImplItem::Const(it) => (&it.vis, it.ident.to_string()),
                        _ => continue,
                    };
                    let allowed = top && of(block) == owner && name == "new";
                    found(visibility, allowed, format!("{}::{name}", of(block)));
                }
            }
            Item::Fn(it) => found(&it.vis, false, format!("fn {}", it.sig.ident)),
            Item::Enum(it) => found(&it.vis, false, format!("enum {}", it.ident)),
            Item::Const(it) => found(&it.vis, false, format!("const {}", it.ident)),
            Item::Static(it) => found(&it.vis, false, format!("static {}", it.ident)),
            Item::Type(it) => found(&it.vis, false, format!("type {}", it.ident)),
            Item::Trait(it) => found(&it.vis, false, format!("trait {}", it.ident)),
            Item::Use(it) => found(&it.vis, false, "use".into()),
            _ => {}
        }
    }
}

/// Модули крейта, названные после `crate::`: имя и строка.
fn named(source: &Source) -> Vec<(String, usize)> {
    let tokens = &source.tokens;
    let mut named = Vec::new();
    for at in places(tokens, &["crate", ":", ":"]) {
        let Some((first, line)) = tokens.get(at + 3) else {
            continue;
        };
        if first != "{" {
            named.push((first.clone(), *line));
            continue;
        }
        let (mut depth, mut start) = (0, false);
        for (token, line) in &tokens[at + 3..] {
            match token.as_str() {
                "{" => (depth, start) = (depth + 1, true),
                "}" => depth -= 1,
                "," => start = true,
                _ if std::mem::take(&mut start) && depth == 1 => {
                    named.push((token.clone(), *line));
                }
                _ => {}
            }
            if depth == 0 {
                break;
            }
        }
    }

    named
}

/// Н2: `exec/`, `world/`, `widget/` компонентов не знают; списки - в `list.rs`.
fn imports(source: &Source, components: &Components, errors: &mut Vec<Finding>) {
    if !["exec", "world", "widget"].contains(&source.dir()) {
        return;
    }
    for (name, line) in named(source) {
        if components.contains_key(&name) {
            errors.push(source.finding("Н2", line, format!("импорт компонента {name}")));
        }
    }
}

/// Н2: старый и новый редакторы друг о друге не знают.
fn strangers(root: &Path, errors: &mut Vec<Finding>) {
    for (krate, other) in [("next", "pepe"), ("pepe", "pepe-next")] {
        let file = format!("crates/{krate}/Cargo.toml");
        let text = std::fs::read_to_string(root.join(&file)).unwrap_or_default();
        for (at, line) in text.lines().enumerate() {
            let name = line.split(['=', '.']).next().unwrap_or("").trim();
            if name == other {
                errors.push(Finding::new(
                    "Н2",
                    &file,
                    at + 1,
                    format!("зависит от {other}"),
                ));
            }
        }
    }
}

/// Н4: состояние компонента без ячеек и статиков.
fn cells(source: &Source, errors: &mut Vec<Finding>) {
    const NAMES: &[&str] = &[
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
    for (at, (token, line)) in source.tokens.iter().enumerate() {
        let lifetime = at > 0 && source.tokens[at - 1].0 == "'";
        let cell = NAMES.contains(&token.as_str()) || token.starts_with("Atomic");
        let exempt = |(file, name, _): &(&str, &str, &str)| *file == source.local && name == token;
        if cell && !lifetime && !CELLS.iter().any(exempt) {
            errors.push(source.finding("Н4", *line, format!("{token} в модуле компонента")));
        }
    }
}

/// Н3 и Н5: вид сброса и разбор своих сообщений.
fn calls(source: &Source, errors: &mut Vec<Finding>) {
    for item in &source.syntax.items {
        let Item::Impl(item) = item else {
            continue;
        };
        if !implements(item, "Component") {
            continue;
        }
        for item in &item.items {
            let ImplItem::Fn(it) = item else {
                continue;
            };
            let line = it.sig.ident.span().start().line;
            if it.sig.ident == "reset_after_panic" && !resets(it.block.stmts.first()) {
                let text = "сброс начинается не с `*self = Self { .., ..Self::default() }`";
                errors.push(source.finding("Н3", line, text));
            }
            if it.sig.ident == "handle" {
                let mut wild = Wild(Vec::new());
                wild.visit_block(&it.block);
                for line in wild.0 {
                    let text = "сообщения в handle разобраны не поимённо";
                    errors.push(source.finding("Н5", line, text));
                }
            }
        }
    }
}

/// `*self = X { .. }` или `*self = X::default()`.
fn resets(first: Option<&Stmt>) -> bool {
    let Some(Stmt::Expr(Expr::Assign(assign), _)) = first else {
        return false;
    };
    if assign.left.to_token_stream().to_string().replace(' ', "") != "*self" {
        return false;
    }
    let default = |expr: &Expr| {
        let text = expr.to_token_stream().to_string().replace(' ', "");

        text.ends_with("::default()")
    };
    match &*assign.right {
        // Без остатка перечислены все поля: забытое не соберётся.
        Expr::Struct(it) => it.rest.as_ref().is_none_or(|rest| default(rest)),
        other => default(other),
    }
}

/// Строки, где сообщение `msg` разобрано с пропуском.
struct Wild(Vec<usize>);

fn is_msg(expr: &Expr) -> bool {
    matches!(expr, Expr::Path(it) if it.path.is_ident("msg"))
}

impl<'ast> Visit<'ast> for Wild {
    fn visit_expr_match(&mut self, it: &'ast syn::ExprMatch) {
        if is_msg(&it.expr) {
            let wild = |pat: &Pat| matches!(pat, Pat::Wild(_) | Pat::Ident(_));
            let arms = it.arms.iter().filter(|arm| wild(&arm.pat));
            self.0.extend(arms.map(|arm| arm.pat.span().start().line));
        }
        visit::visit_expr_match(self, it);
    }

    fn visit_expr_let(&mut self, it: &'ast syn::ExprLet) {
        if is_msg(&it.expr) {
            self.0.push(it.span().start().line);
        }
        visit::visit_expr_let(self, it);
    }

    fn visit_local(&mut self, it: &'ast syn::Local) {
        if let Some(init) = it.init.as_ref().filter(|init| init.diverge.is_some())
            && is_msg(&init.expr)
        {
            self.0.push(it.span().start().line);
        }
        visit::visit_local(self, it);
    }
}

/// Действия `Act::X`, у которых есть владелец.
#[derive(Default)]
struct Owned(BTreeSet<String>);

impl Owned {
    fn add(&mut self, path: &syn::Path) {
        let names: Vec<String> = path
            .segments
            .iter()
            .map(|it| it.ident.to_string())
            .collect();
        if let [act, name] = names.as_slice()
            && act == "Act"
        {
            self.0.insert(name.clone());
        }
    }

    fn pattern(&mut self, pat: &Pat) {
        match pat {
            Pat::Path(it) => self.add(&it.path),
            Pat::Or(it) => it.cases.iter().for_each(|it| self.pattern(it)),
            _ => {}
        }
    }
}

/// Действия, перечисленные массивом, - `acts` областей.
impl<'ast> Visit<'ast> for Owned {
    fn visit_expr_array(&mut self, it: &'ast syn::ExprArray) {
        for element in &it.elems {
            if let Expr::Path(path) = element {
                self.add(&path.path);
            }
        }
        visit::visit_expr_array(self, it);
    }
}

/// Образцы разбора `act` в таблице домов.
struct Homes<'a>(&'a mut Owned);

impl<'ast> Visit<'ast> for Homes<'_> {
    fn visit_arm(&mut self, it: &'ast syn::Arm) {
        self.0.pattern(&it.pat);
        visit::visit_arm(self, it);
    }
}

/// Н6: у каждого действия есть область, которая его берёт, или дом.
fn acts(sources: &[Source], components: &Components, errors: &mut Vec<Finding>) {
    let mut owned = Owned::default();
    for source in sources {
        if components.contains_key(source.dir()) {
            owned.visit_file(&source.syntax);
        }
        for item in &source.syntax.items {
            if let Item::Fn(it) = item
                && source.local == "list.rs"
                && it.sig.ident == "home"
            {
                Homes(&mut owned).visit_block(&it.block);
            }
        }
    }
    for source in sources.iter().filter(|source| source.dir() == "exec") {
        for item in &source.syntax.items {
            let Item::Enum(it) = item else {
                continue;
            };
            let homeless = |it: &&syn::Variant| !owned.0.contains(&it.ident.to_string());
            for variant in it.variants.iter().filter(homeless) {
                if it.ident == "Act" {
                    let line = variant.ident.span().start().line;
                    let text = format!("у Act::{} нет ни области, ни дома", variant.ident);
                    errors.push(source.finding("Н6", line, text));
                }
            }
        }
    }
}

/// Граф для ревью: строка на связь.
fn graph(sources: &[Source], components: &Components) -> String {
    let mut lines = BTreeSet::new();
    let owners = owners(sources, components);
    for source in sources {
        let Some(name) = components.get(source.dir()) else {
            continue;
        };
        let tokens = &source.tokens;
        let word = |at: usize| tokens.get(at).map_or("", |(token, _)| token);
        for at in 0..tokens.len() {
            let path = word(at + 1) == ":" && word(at + 2) == ":";
            let generic = path && word(at + 3) == "<";
            let to = owners.get(word(at)).filter(|to| path && *to != name);
            let what = match word(at) {
                _ if to.is_some() => format!("шлёт {}", to.map_or("", |it| it)),
                "ask" if generic => format!("спрашивает {}", word(at + 4)),
                "see" | "ids" | "version" if generic => format!("читает {}", word(at + 4)),
                "place" if word(at + 1) == "(" => "читает Place".into(),
                "Family" if path => format!("следит за {}", word(at + 3)),
                "Touch" if path => format!("Touch::{}", word(at + 3)),
                "Writes" => "keep: полоса Writes".into(),
                it @ ("keep" | "sign") if word(at + 1) == "(" => it.to_owned(),
                _ => continue,
            };
            lines.insert(format!("{name} {what}\n"));
        }
    }

    lines.into_iter().collect()
}

/// Тип сообщений - чей он.
fn owners(sources: &[Source], components: &Components) -> BTreeMap<String, String> {
    let mut owners = BTreeMap::new();
    for source in sources.iter().filter(|source| source.name() == "msg.rs") {
        for item in &source.syntax.items {
            if let Item::Enum(it) = item
                && it.ident.to_string().ends_with("Msg")
                && let Some(name) = components.get(source.dir())
            {
                owners.insert(it.ident.to_string(), name.clone());
            }
        }
    }

    owners
}
