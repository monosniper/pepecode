//! Доступ: К4 (`App`/`Parts`, литералы билетов, `Effect::`), К6 (видимость в модулях компонентов),
//! К7 (компоненты, нейтральные, непомеченные модули), К15 (приватные поля `Parts`, обращения тестов).

use std::collections::BTreeMap;

use proc_macro2::{TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{ImplItem, Item, Visibility};

use crate::model::{File, Krate, Res, is_test, last_ident, line, segs, use_paths, walk};
use crate::{Ctx, Finding, Found, Owner};

pub fn check(ctx: &Ctx, found: &mut Found) {
    parts(ctx, found);
    for (_, file) in ctx.model.pepe() {
        refs(ctx, file, found);
    }
    visibility(ctx, found);
    crate::marks::check(ctx, found);
}

/// К4: `app/parts.rs` - тело `components!` ≤ 100 строк, у полей шаблона нет `pub`, вне макроса `fn` нет;
/// поля с `pub` в вызове `components!(..)` (через `$vis` шаблона) - храповик "К4 pub", только вниз.
fn parts(ctx: &Ctx, found: &mut Found) {
    let Some(file) = ctx.model.by_rel("crates/pepe/src/app/parts.rs") else {
        return;
    };
    if let Some((_, entries)) = crate::types::parts_entries(file) {
        let open = entries.iter().filter(|(_, open)| *open).count();
        found.count("К4 pub", open, false);
        found.row(
            "К4",
            format!("полей Parts с pub в components!(..) {open}"),
            "0, только вниз",
        );
    }
    for item in &file.ast.items {
        match item {
            Item::Macro(m) if m.ident.as_ref().is_some_and(|i| i == "components") => {
                let (start, end) = (line(m.span()), m.span().end().line);
                if end + 1 - start > 100 {
                    let text = format!("macro_rules! components {} строк > 100", end + 1 - start);
                    found.push(Finding::new("К4", &file.rel, start, text));
                }
                if let Some(at) = pub_in_struct(m.mac.tokens.clone(), false) {
                    found.push(Finding::new(
                        "К4",
                        &file.rel,
                        at,
                        "поле Parts с `pub` в шаблоне components!",
                    ));
                }
            }
            Item::Fn(f) => {
                found.push(Finding::new(
                    "К4",
                    &file.rel,
                    line(f.sig.span()),
                    "fn в parts.rs вне макроса",
                ));
            }
            Item::Impl(i) => {
                for it in &i.items {
                    if let ImplItem::Fn(f) = it {
                        found.push(Finding::new(
                            "К4",
                            &file.rel,
                            line(f.sig.span()),
                            "fn в parts.rs вне макроса",
                        ));
                    }
                }
            }
            _ => {}
        }
    }
}

/// Строка `pub` внутри `struct Parts { .. }` в токенах шаблона.
fn pub_in_struct(tokens: TokenStream, inside: bool) -> Option<usize> {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    for (i, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Ident(ident) if inside && ident == "pub" => {
                return Some(ident.span().start().line);
            }
            TokenTree::Group(group) => {
                let named = i >= 2
                    && matches!(&tokens[i - 1], TokenTree::Ident(n) if n == "Parts")
                    && matches!(&tokens[i - 2], TokenTree::Ident(s) if s == "struct");
                if let Some(at) = pub_in_struct(group.stream(), inside || named) {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

struct Refs<'a> {
    ctx: &'a Ctx<'a>,
    file: &'a File,
    test: bool,
    out: Vec<Finding>,
}

impl Refs<'_> {
    fn res(&self, segs: &[String]) -> Res {
        self.ctx.model.resolve(Krate::Pepe, &self.file.module, segs)
    }

    fn is_app(&self, path: &syn::Path, names: &[&str]) -> Option<String> {
        let name = path.segments.last()?.ident.to_string();
        if !names.contains(&name.as_str()) {
            return None;
        }
        match self.res(&segs(path)) {
            Res::Local(Krate::Pepe, m, n) if m.starts_with("app") => Some(n),
            Res::Unknown => Some(name),
            _ => None,
        }
    }
}

impl<'ast> Visit<'ast> for Refs<'_> {
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        for e in crate::model::macro_exprs(m) {
            Visit::visit_expr(self, &e);
        }
    }

    fn visit_type_reference(&mut self, r: &'ast syn::TypeReference) {
        if let syn::Type::Path(p) = &*r.elem {
            let local = &self.file.local;
            let at = line(r.span());
            if r.mutability.is_some() && !local.starts_with("app/") {
                if let Some(name) = self.is_app(&p.path, &["App", "Parts"]) {
                    self.out.push(Finding::new(
                        "К4",
                        &self.file.rel,
                        at,
                        format!("&mut {name} вне app/"),
                    ));
                }
            } else if r.mutability.is_none()
                && !self.test
                && !local.starts_with("frame/")
                && !local.starts_with("scenarios/")
                && self.is_app(&p.path, &["Parts"]).is_some()
            {
                self.out.push(Finding::new(
                    "К4",
                    &self.file.rel,
                    at,
                    "&Parts вне frame/, scenarios/ и тестов",
                ));
            }
        }
        visit::visit_type_reference(self, r);
    }

    fn visit_expr_struct(&mut self, e: &'ast syn::ExprStruct) {
        let name = e
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        if ["Asker", "Ticket", "By"].contains(&name.as_str()) && self.file.local != "app/ask.rs" {
            let text = format!("литерал `{name} {{` вне app/ask.rs");
            self.out
                .push(Finding::new("К4", &self.file.rel, line(e.span()), text));
        }
        visit::visit_expr_struct(self, e);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        let s = segs(path);
        if !self.file.local.starts_with("app/")
            && let Some(at) = s.iter().position(|x| x == "Effect")
            && at + 1 < s.len()
            && matches!(self.res(&s[..=at]), Res::Local(Krate::Pepe, ref m, _) if m.starts_with("app"))
        {
            let text = format!("Effect::{} вне app/", s[at + 1]);
            self.out
                .push(Finding::new("К4", &self.file.rel, line(path.span()), text));
        }
        visit::visit_path(self, path);
    }
}

fn refs(ctx: &Ctx, file: &File, found: &mut Found) {
    let mut out = Vec::new();
    walk(&file.ast.items, file.test, &mut |item, test| {
        if matches!(item, Item::Mod(_)) {
            return;
        }
        let mut v = Refs {
            ctx,
            file,
            test,
            out: Vec::new(),
        };
        v.visit_item(item);
        out.extend(v.out);
    });
    for f in out {
        found.push(f);
    }
}

/// Подмодуль `name` файла `file` - нейтральный.
fn neutral_child(ctx: &Ctx, file: &File, name: &str) -> bool {
    let dir = match file.local.strip_suffix("/mod.rs") {
        Some(dir) => dir,
        None => file.local.trim_end_matches(".rs"),
    };

    matches!(
        ctx.owner_local(&format!("{dir}/{name}.rs")),
        Owner::Neutral(_)
    )
}

fn private(vis: &Visibility) -> bool {
    matches!(vis, Visibility::Inherited)
}

/// К6: видимость элементов модулей компонентов, `pub use`, `view.rs`, `msg.rs`, чтение `Cx.measure`.
fn visibility(ctx: &Ctx, found: &mut Found) {
    let mut total = 0;
    let mut owned: BTreeMap<String, Vec<&File>> = BTreeMap::new();
    for (_, file) in ctx.model.pepe() {
        measure_calls(ctx, file, found, &mut total);
        let Some(part) = ctx.part(file) else {
            continue;
        };
        let path = ctx.module_path(&part).unwrap_or_default().to_string();
        owned.entry(part.clone()).or_default().push(file);
        if file.test {
            continue;
        }
        let name = file.local.strip_prefix(&format!("{path}/")).unwrap_or("");
        let open = name == "msg.rs" || name == "view.rs";
        let mut push = |at: usize, text: String| {
            total += 1;
            found.push(Finding::new("К6", &file.rel, at, text));
        };
        walk(&file.ast.items, false, &mut |item, test| {
            if test {
                return;
            }
            match item {
                Item::Use(u) if !private(&u.vis) => {
                    let inside = use_paths(&u.tree).iter().all(|p| within(file, p, &path));
                    if !open {
                        push(line(u.span()), "pub use вне msg.rs/view.rs".into());
                    } else if !inside {
                        push(line(u.span()), "pub use не своего элемента".into());
                    }
                }
                Item::Impl(i) => {
                    let own = last_ident(&i.self_ty).is_some_and(|n| n == part);
                    for it in &i.items {
                        let ImplItem::Fn(f) = it else {
                            continue;
                        };
                        if is_test(&f.attrs) {
                            continue;
                        }
                        if name == "view.rs"
                            && let Some(r) = f.sig.receiver()
                            && !matches!(r.kind, syn::ReceiverKind::Reference(_, _, None))
                        {
                            push(
                                line(f.sig.span()),
                                format!("метод `{}` в view.rs не &self", f.sig.ident),
                            );
                        }
                        if !open && !private(&f.vis) && !(own && f.sig.ident == "new") {
                            push(
                                line(f.sig.span()),
                                format!("`{}` виден вне модуля", f.sig.ident),
                            );
                        }
                    }
                }
                Item::Struct(s) if !open => {
                    if !private(&s.vis) && s.ident != part {
                        push(
                            line(s.ident.span()),
                            format!("`{}` виден вне модуля", s.ident),
                        );
                    }
                    for field in &s.fields {
                        if !private(&field.vis) {
                            let name = field
                                .ident
                                .as_ref()
                                .map(|i| i.to_string())
                                .unwrap_or_default();
                            push(
                                line(field.span()),
                                format!("поле `{}.{name}` видно вне модуля", s.ident),
                            );
                        }
                    }
                }
                // `pub(crate) mod msg;` и `mod view` - двери модуля наружу; нейтральный модуль
                // внутри компонента виден всем (3.11).
                Item::Mod(m)
                    if !open
                        && !private(&m.vis)
                        && m.ident != "msg"
                        && m.ident != "view"
                        && !neutral_child(ctx, file, &m.ident.to_string()) =>
                {
                    push(
                        line(m.span()),
                        format!("модуль `{}` виден вне модуля", m.ident),
                    );
                }
                Item::Mod(_) | Item::Use(_) => {}
                other if !open => {
                    if let Some(vis) = vis_of(other)
                        && !private(vis)
                    {
                        push(
                            line(other.span()),
                            "элемент виден вне модуля (не msg.rs/view.rs)".into(),
                        );
                    }
                }
                _ => {}
            }
        });
    }
    for (part, files) in &owned {
        let path = ctx.module_path(part).unwrap_or_default();
        if !files.iter().any(|f| f.local == format!("{path}/msg.rs")) {
            let main = files
                .iter()
                .find(|f| f.local == format!("{path}.rs") || f.local == format!("{path}/mod.rs"));
            let rel = main
                .or(files.first())
                .map(|f| f.rel.clone())
                .unwrap_or_default();
            total += 1;
            found.push(
                Finding::new("К6", &rel, 1, format!("у {part} нет {path}/msg.rs"))
                    .keyed(format!("{path}/msg.rs")),
            );
        }
    }
    found.count("К6", total, false);
    found.row("К6", total, 0);
}

fn vis_of(item: &Item) -> Option<&Visibility> {
    match item {
        Item::Const(i) => Some(&i.vis),
        Item::Enum(i) => Some(&i.vis),
        Item::Fn(i) => Some(&i.vis),
        Item::Static(i) => Some(&i.vis),
        Item::Trait(i) => Some(&i.vis),
        Item::Type(i) => Some(&i.vis),
        Item::Union(i) => Some(&i.vis),
        Item::Mod(i) => Some(&i.vis),
        _ => None,
    }
}

/// Путь `use` из файла ведёт внутрь модуля `path` (от `src`).
fn within(file: &File, use_path: &[String], path: &str) -> bool {
    let Some(abs) = absolute(file, use_path) else {
        return false;
    };
    let joined = abs.join("/");
    joined == path || joined.starts_with(&format!("{path}/"))
}

/// Путь `use` от корня крейта (`crate::`, `self::`, `super::`); внешний - `None`.
pub fn absolute(file: &File, use_path: &[String]) -> Option<Vec<String>> {
    let mut base: Vec<String> = if file.module.is_empty() {
        Vec::new()
    } else {
        file.module.split('/').map(String::from).collect()
    };
    let mut rest = use_path;
    match rest.first().map(String::as_str) {
        Some("crate") => {
            base.clear();
            rest = &rest[1..];
        }
        Some("self") => rest = &rest[1..],
        Some("super") => {
            while rest.first().is_some_and(|s| s == "super") {
                base.pop();
                rest = &rest[1..];
            }
        }
        _ => return None,
    }
    base.extend(rest.iter().cloned());
    Some(base)
}

struct MeasureCalls<'a> {
    only: &'a [(String, Vec<String>)],
    part: Option<String>,
    rel: &'a str,
    out: Vec<Finding>,
    /// Имена, за которыми мерка: `let m = &cx.measure;`, параметр типа `Measure`.
    held: Vec<String>,
}

/// Выражение - мерка: поле `measure`, имя за которым мерка, ссылка или скобки вокруг них.
fn measure_expr(e: &syn::Expr, held: &[String]) -> bool {
    match e {
        syn::Expr::Field(f) => matches!(&f.member, syn::Member::Named(n) if n == "measure"),
        syn::Expr::Path(p) => p
            .path
            .get_ident()
            .is_some_and(|i| held.contains(&i.to_string())),
        syn::Expr::Reference(r) => measure_expr(&r.expr, held),
        syn::Expr::Paren(p) => measure_expr(&p.expr, held),
        syn::Expr::Unary(u) => measure_expr(&u.expr, held),
        syn::Expr::MethodCall(m) => {
            ["clone", "as_ref", "borrow"].contains(&m.method.to_string().as_str())
                && measure_expr(&m.receiver, held)
        }
        _ => false,
    }
}

fn pat_names(pat: &syn::Pat, out: &mut Vec<String>) {
    match pat {
        syn::Pat::Ident(i) => out.push(i.ident.to_string()),
        syn::Pat::Type(t) => pat_names(&t.pat, out),
        syn::Pat::Reference(r) => pat_names(&r.pat, out),
        _ => {}
    }
}

impl MeasureCalls<'_> {
    fn check(&mut self, method: &str, at: usize) {
        if let Some((_, who)) = self.only.iter().find(|(m, _)| m == method) {
            let allowed = self.part.as_ref().is_some_and(|p| who.contains(p));
            if !allowed {
                let text = format!("Cx.measure.{method}() - только {}", who.join(", "));
                self.out.push(Finding::new("К6", self.rel, at, text));
            }
        }
    }
}

impl<'ast> Visit<'ast> for MeasureCalls<'_> {
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        for e in crate::model::macro_exprs(m) {
            Visit::visit_expr(self, &e);
        }
    }

    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        let held = std::mem::take(&mut self.held);
        visit::visit_impl_item_fn(self, f);
        self.held = held;
    }

    fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
        let held = std::mem::take(&mut self.held);
        visit::visit_item_fn(self, f);
        self.held = held;
    }

    fn visit_local(&mut self, l: &'ast syn::Local) {
        if let Some(init) = &l.init
            && measure_expr(&init.expr, &self.held)
        {
            pat_names(&l.pat, &mut self.held);
        }
        visit::visit_local(self, l);
    }

    fn visit_fn_arg(&mut self, a: &'ast syn::FnArg) {
        if let syn::FnArg::Typed(t) = a
            && crate::model::last_ident(&t.ty).is_some_and(|n| n == "Measure")
        {
            pat_names(&t.pat, &mut self.held);
        }
        visit::visit_fn_arg(self, a);
    }

    fn visit_expr_closure(&mut self, c: &'ast syn::ExprClosure) {
        for input in &c.inputs {
            if let syn::Pat::Type(t) = input
                && crate::model::last_ident(&t.ty).is_some_and(|n| n == "Measure")
            {
                pat_names(&t.pat, &mut self.held);
            }
        }
        visit::visit_expr_closure(self, c);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if measure_expr(&call.receiver, &self.held) {
            self.check(&call.method.to_string(), line(call.method.span()));
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
        // `Measure::hits` - вызов или значение функции.
        let s = segs(&p.path);
        if s.len() >= 2 && s[s.len() - 2] == "Measure" {
            self.check(&s[s.len() - 1], line(p.span()));
        }
        visit::visit_expr_path(self, p);
    }
}

fn measure_calls(ctx: &Ctx, file: &File, found: &mut Found, total: &mut usize) {
    let only = ctx.frozen.only();
    let mut v = MeasureCalls {
        only: &only,
        part: ctx.part(file),
        rel: &file.rel,
        out: Vec::new(),
        held: Vec::new(),
    };
    walk(&file.ast.items, file.test, &mut |item, test| {
        if !test && !matches!(item, Item::Mod(_)) {
            v.visit_item(item);
        }
    });
    *total += v.out.len();
    for f in v.out {
        found.push(f);
    }
}
