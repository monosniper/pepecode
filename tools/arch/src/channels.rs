//! Старый путь мимо сообщений - храповики по файлу, только вниз: каналы мимо матрицы К14 (`within`,
//! `command`/`command!`/`command_cx`, `App::send`, потоки без `lost` - `Fx::spawn`,
//! `legacy_background`, итог `Fx::report`) и вызовы открытых мутаторов переведённых владельцев
//! (`TRANSLATED`) вне их модуля (К6).

use std::collections::{BTreeMap, BTreeSet};

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, ImplItem, Item};

use crate::model::{is_test, last_ident, line, segs, walk};
use crate::{Ctx, Finding, Found};

pub fn check(ctx: &Ctx, found: &mut Found) {
    let fields = part_fields(ctx);
    let mutators = mutators(ctx);
    for (_, file) in ctx.model.pepe() {
        let part = ctx.part(file);
        let mut v = Channels {
            out: Vec::new(),
            app: false,
            fields: &fields,
            mutators: &mutators,
            part,
        };
        walk(&file.ast.items, file.test, &mut |item, test| {
            if test || matches!(item, Item::Mod(_)) {
                return;
            }
            v.app =
                matches!(item, Item::Impl(i) if last_ident(&i.self_ty).is_some_and(|n| n == "App"));
            v.visit_item(item);
        });
        for (k, what, at) in v.out {
            let text = match k {
                "К14" => format!("{what}: старый путь мимо сообщений (храповик по файлу)"),
                _ => format!("{what}: мутатор переведённого владельца мимо сообщений"),
            };
            found.push(Finding::new(k, &file.rel, at, text).keyed(format!("{what} {}", file.rel)));
        }
    }
}

/// Поле `Parts` -> компонент (`texts` -> `Texts`) по вызову `components!(..)`.
fn part_fields(ctx: &Ctx) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(file) = ctx.model.by_rel("crates/pepe/src/app/parts.rs") else {
        return out;
    };
    for item in &file.ast.items {
        let Item::Macro(m) = item else {
            continue;
        };
        if m.ident.is_some() || !m.mac.path.is_ident("components") {
            continue;
        }
        let mut last: Option<String> = None;
        let mut field: Option<String> = None;
        for token in m.mac.tokens.clone() {
            match token {
                proc_macro2::TokenTree::Ident(i) if i != "pub" && i != "crate" => {
                    last = Some(i.to_string())
                }
                proc_macro2::TokenTree::Punct(p) if p.as_char() == ':' => field = last.take(),
                proc_macro2::TokenTree::Punct(p) if p.as_char() == ',' => {
                    if let (Some(f), Some(c)) = (field.take(), last.take()) {
                        out.insert(f, c);
                    }
                }
                _ => {}
            }
        }
        if let (Some(f), Some(c)) = (field, last) {
            out.insert(f, c);
        }
    }
    out
}

/// Переведённый владелец -> его методы с `&mut self`, видимые вне модуля.
fn mutators(ctx: &Ctx) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (_, file) in ctx.model.pepe() {
        let Some(part) = ctx.part(file) else {
            continue;
        };
        if !ctx.frozen.translated.contains(&part) {
            continue;
        }
        walk(&file.ast.items, file.test, &mut |item, test| {
            let Item::Impl(i) = item else {
                return;
            };
            if test || i.trait_.is_some() || last_ident(&i.self_ty).as_ref() != Some(&part) {
                return;
            }
            for it in &i.items {
                let ImplItem::Fn(f) = it else {
                    continue;
                };
                let open = !matches!(f.vis, syn::Visibility::Inherited);
                let mutating = f
                    .sig
                    .receiver()
                    .is_some_and(|r| matches!(r.kind, syn::ReceiverKind::Reference(_, _, Some(_))));
                if open && mutating && !is_test(&f.attrs) {
                    out.entry(part.clone())
                        .or_default()
                        .insert(f.sig.ident.to_string());
                }
            }
        });
    }
    out
}

struct Channels<'a> {
    out: Vec<(&'static str, String, usize)>,
    /// Внутри `impl App`: `self.send(..)` - `App::send`.
    app: bool,
    fields: &'a BTreeMap<String, String>,
    mutators: &'a BTreeMap<String, BTreeSet<String>>,
    part: Option<String>,
}

impl Channels<'_> {
    /// Чей мутатор: получатель - поле `Parts` переведённого (`app.parts.texts`, `texts`).
    fn owner(&self, receiver: &Expr) -> Option<String> {
        let name = match receiver {
            Expr::Field(f) => match &f.member {
                syn::Member::Named(n) => n.to_string(),
                _ => return None,
            },
            Expr::Path(p) => p.path.get_ident()?.to_string(),
            Expr::Paren(p) => return self.owner(&p.expr),
            Expr::Reference(r) => return self.owner(&r.expr),
            Expr::Unary(u) => return self.owner(&u.expr),
            _ => return None,
        };
        self.fields.get(&name).cloned()
    }

    fn mutator(&mut self, part: &str, method: &str, at: usize) {
        if self.part.as_deref() == Some(part) {
            return;
        }
        if self.mutators.get(part).is_some_and(|m| m.contains(method)) {
            self.out.push(("К6", format!("{part}::{method}"), at));
        }
    }
}

impl<'ast> Visit<'ast> for Channels<'_> {
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        if m.path.is_ident("command") {
            self.out
                .push(("К14", "command!".into(), line(m.path.span())));
        }
        for e in crate::model::macro_exprs(m) {
            Visit::visit_expr(self, &e);
        }
    }

    fn visit_expr_method_call(&mut self, c: &'ast syn::ExprMethodCall) {
        let method = c.method.to_string();
        let at = line(c.method.span());
        let app_receiver = match &*c.receiver {
            Expr::Path(p) => p.path.is_ident("app") || (self.app && p.path.is_ident("self")),
            Expr::Field(f) => matches!(&f.member, syn::Member::Named(n) if n == "app"),
            _ => false,
        };
        let channel = match method.as_str() {
            "within" | "command_cx" | "legacy_background" | "report" => true,
            "command" => c.args.len() == 2,
            "spawn" => c.args.len() == 2,
            "send" => app_receiver && c.args.len() == 1,
            _ => false,
        };
        if channel {
            let name = match method.as_str() {
                "send" => "App::send".to_string(),
                "spawn" | "report" | "legacy_background" => format!("Fx::{method}"),
                _ => format!("App::{method}"),
            };
            self.out.push(("К14", name, at));
        }
        if let Some(part) = self.owner(&c.receiver) {
            self.mutator(&part, &method, at);
        }
        visit::visit_expr_method_call(self, c);
    }

    fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
        // `Texts::edit` - вызов или значение функции (`command_cx(.., Texts::edit)`).
        let s = segs(&p.path);
        if s.len() >= 2 {
            let part = s[s.len() - 2].clone();
            self.mutator(&part, &s[s.len() - 1], line(p.span()));
        }
        visit::visit_expr_path(self, p);
    }
}
