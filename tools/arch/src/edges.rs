//! К14: кто кому шлёт, вопросы, ответы, службы, ввод, слушатели.

use std::collections::{BTreeMap, BTreeSet};

use quote::ToTokens;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, FnArg, ImplItem, Item, Pat, Signature, Type};

use crate::leaves::{architecture, bridges_check, keyed_rows, leaves, matrix, msg_enums};
use crate::model::{File, last_ident, line, segs, walk};
use crate::{Ctx, Finding, Found};

/// Вызов у `Fx`: метод, строка, функция, аргументы.
struct Call {
    method: String,
    line: usize,
    func: String,
    /// Путь первого аргумента (`.to`, `.fact`) или второго (`.update`, `.answer`).
    target: Option<Vec<String>>,
    /// `.ask::<A>()` - `A`.
    ask: Option<String>,
}

#[derive(Default)]
struct Calls {
    calls: Vec<Call>,
    fx: BTreeSet<String>,
    func: String,
    /// `fx` не получателем вызова и не аргументом: строка, как употреблён.
    misuse: Vec<(usize, String)>,
    /// `app.send(..)` внутри моста `fx.legacy(..)`: строка, путь сообщения.
    sends: Vec<(usize, Option<Vec<String>>)>,
    bridge: usize,
}

fn path_of(expr: &Expr) -> Option<Vec<String>> {
    match expr {
        Expr::Path(p) => Some(segs(&p.path)),
        Expr::Call(c) => path_of(&c.func),
        Expr::Struct(s) => Some(segs(&s.path)),
        Expr::Paren(p) => path_of(&p.expr),
        _ => None,
    }
}

fn is_fx(expr: &Expr, fx: &BTreeSet<String>) -> bool {
    match expr {
        Expr::Path(p) => p
            .path
            .get_ident()
            .is_some_and(|i| fx.contains(&i.to_string())),
        Expr::Unary(u) => is_fx(&u.expr, fx),
        Expr::Reference(r) => is_fx(&r.expr, fx),
        Expr::Paren(p) => is_fx(&p.expr, fx),
        _ => false,
    }
}

impl<'ast> Visit<'ast> for Calls {
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        for e in crate::model::macro_exprs(m) {
            Visit::visit_expr(self, &e);
        }
    }

    fn visit_expr_closure(&mut self, c: &'ast syn::ExprClosure) {
        // Параметр замыкания `fx` (без типа) или с типом `Fx` - тот же `Fx`.
        let mut added = Vec::new();
        for input in &c.inputs {
            let (pat, ty) = match input {
                Pat::Type(t) => (&*t.pat, Some(&*t.ty)),
                other => (other, None),
            };
            if let Pat::Ident(i) = pat {
                let name = i.ident.to_string();
                let typed = ty.is_some_and(|t| last_ident(t).is_some_and(|n| n == "Fx"));
                if (typed || (ty.is_none() && name == "fx")) && self.fx.insert(name.clone()) {
                    added.push(name);
                }
            }
        }
        visit::visit_expr_closure(self, c);
        for name in added {
            self.fx.remove(&name);
        }
    }

    fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
        if let Some(i) = p.path.get_ident()
            && self.fx.contains(&i.to_string())
        {
            self.misuse.push((line(i.span()), i.to_string()));
        }
        visit::visit_expr_path(self, p);
    }

    fn visit_expr_call(&mut self, c: &'ast syn::ExprCall) {
        self.visit_expr(&c.func);
        for a in &c.args {
            if !is_fx(a, &self.fx) {
                self.visit_expr(a);
            }
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        if is_fx(&call.receiver, &self.fx) {
            let arg = match method.as_str() {
                "update" | "answer" => call.args.iter().nth(1),
                _ => call.args.first(),
            };
            let ask = call
                .turbofish
                .as_ref()
                .and_then(|t| t.args.first())
                .and_then(|g| match g {
                    syn::GenericArgument::Type(t) => last_ident(t),
                    _ => None,
                });
            self.calls.push(Call {
                method: method.clone(),
                line: line(call.method.span()),
                func: self.func.clone(),
                target: arg.and_then(path_of),
                ask,
            });
        } else {
            self.visit_expr(&call.receiver);
        }
        let app = matches!(&*call.receiver, Expr::Path(p) if p.path.is_ident("app"));
        if self.bridge > 0 && app && method == "send" {
            let target = call.args.first().and_then(path_of);
            self.sends.push((line(call.method.span()), target));
        }
        let bridge = is_fx(&call.receiver, &self.fx) && method == "legacy";
        self.bridge += usize::from(bridge);
        for a in &call.args {
            if !is_fx(a, &self.fx) {
                self.visit_expr(a);
            }
        }
        self.bridge -= usize::from(bridge);
    }
}

fn fx_params(sig: &Signature) -> BTreeSet<String> {
    sig.inputs
        .iter()
        .filter_map(|a| match a {
            FnArg::Typed(t) if last_ident(&t.ty).is_some_and(|n| n == "Fx") => match &*t.pat {
                Pat::Ident(i) => Some(i.ident.to_string()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Функции файла (не тестовые): подпись и тело.
fn functions(file: &File) -> Vec<(Signature, syn::Block)> {
    let mut out = Vec::new();
    walk(&file.ast.items, file.test, &mut |item, test| {
        if test {
            return;
        }
        match item {
            Item::Fn(f) => out.push((f.sig.clone(), (*f.block).clone())),
            Item::Impl(i) => {
                for it in &i.items {
                    if let ImplItem::Fn(f) = it
                        && !crate::model::is_test(&f.attrs)
                    {
                        out.push((f.sig.clone(), f.block.clone()));
                    }
                }
            }
            _ => {}
        }
    });
    out
}

/// Факты в образцах `on_fact`.
struct Listens(BTreeSet<String>);

impl<'ast> Visit<'ast> for Listens {
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        use syn::parse::{ParseStream, Parser};
        let pattern = |input: ParseStream| -> syn::Result<Pat> {
            let _: Expr = input.parse()?;
            let _: syn::Token![,] = input.parse()?;
            let pat = Pat::parse_multi_with_leading_vert(input)?;
            let _: proc_macro2::TokenStream = input.parse()?;
            Ok(pat)
        };
        if m.path.is_ident("matches")
            && let Ok(pat) = pattern.parse2(m.tokens.clone())
        {
            Visit::visit_pat(self, &pat);
        }
    }

    fn visit_pat(&mut self, pat: &'ast Pat) {
        let path = match pat {
            Pat::TupleStruct(p) => Some(&p.path),
            Pat::Struct(p) => Some(&p.path),
            Pat::Path(p) => Some(&p.path),
            _ => None,
        };
        if let Some(path) = path {
            let s = segs(path);
            if let Some(at) = s.iter().position(|x| x == "Fact")
                && let Some(v) = s.get(at + 1)
            {
                self.0.insert(v.clone());
            }
        }
        visit::visit_pat(self, pat);
    }
}

/// `<X>Msg::V` или `<вход X>::V` в пути: `X`, `V`.
fn msg_target(path: &[String], names: &BTreeMap<String, String>) -> Option<(String, String)> {
    if let Some(at) = path.iter().position(|s| names.contains_key(s)) {
        return Some((names[&path[at]].clone(), path.get(at + 1)?.clone()));
    }
    let at = path
        .iter()
        .position(|s| s.ends_with("Msg") && s.len() > 3)?;
    Some((
        path[at].trim_end_matches("Msg").to_string(),
        path.get(at + 1)?.clone(),
    ))
}

struct Site<'a> {
    part: String,
    file: &'a File,
    call: Call,
}

pub fn check(ctx: &Ctx, found: &mut Found) {
    let services = ctx.frozen.names("Службы");
    let input = ctx.frozen.names("Ввод");
    let outside = ctx.frozen.names("Вне предела");
    let act_input = ctx.frozen.names("Вход действий");
    let several = ctx.frozen.list("Ввод несколько");
    let limit = ctx.frozen.number("Предел");
    let mid = ctx.frozen.names("Промежуточные");
    let any = ctx.frozen.names("Любые");
    let names = crate::leaves::msg_names(ctx);
    let mut sites: Vec<Site> = Vec::new();
    let mut listens: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut bridges = Vec::new();
    for (_, file) in ctx.model.pepe() {
        let part = ctx.part(file);
        for (sig, block) in functions(file) {
            let fx = fx_params(&sig);
            {
                let mut v = Calls {
                    fx,
                    func: sig.ident.to_string(),
                    ..Calls::default()
                };
                v.visit_block(&block);
                for (at, name) in &v.misuse {
                    let text = format!(
                        "`{name}` (Fx) не получатель вызова и не аргумент: эффекты мимо матрицы"
                    );
                    found.push(Finding::new("К14", &file.rel, *at, text));
                }
                for (at, target) in &v.sends {
                    let shown = target.as_ref().map_or("?".to_string(), |p| p.join("::"));
                    let text = format!("app.send({shown}) в мосте - ребро мимо матрицы К14");
                    found.push(
                        Finding::new("К14", &file.rel, *at, text)
                            .keyed(format!("мост {}", file.rel)),
                    );
                }
                for call in v.calls {
                    if call.method == "legacy" {
                        bridges.push((file, call.line));
                    } else if let Some(part) = &part {
                        sites.push(Site {
                            part: part.clone(),
                            file,
                            call,
                        });
                    }
                }
            }
            if let Some(part) = &part
                && sig.ident == "on_fact"
            {
                let mut l = Listens(BTreeSet::new());
                l.visit_block(&block);
                let set = listens.entry(part.clone()).or_default();
                set.extend(l.0.iter().cloned());
                let texts = ["Opened", "Edited", "Closed"];
                if texts.iter().any(|t| l.0.contains(*t)) && !l.0.contains("Resynced") {
                    let text = format!("{part}: on_fact слушает копии текстов без Resynced");
                    found.push(Finding::new("К14", &file.rel, line(sig.ident.span()), text));
                }
            }
            if let Some(part) = &part
                && input.contains(part)
                && in_dispatch(&file.local, ctx.module_path(part).unwrap_or_default())
            {
                dispatch_params(&sig, file, found);
            }
        }
    }
    let msgs = msg_enums(ctx);
    let mut to: BTreeMap<String, Vec<(String, usize, String)>> = BTreeMap::new();
    let mut asks: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut answers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut per_fn: BTreeMap<(String, String, String), Vec<usize>> = BTreeMap::new();
    for site in &sites {
        let (part, call, rel) = (&site.part, &site.call, site.file.rel.as_str());
        let mut push = |text: String| found.push(Finding::new("К14", rel, call.line, text));
        match call.method.as_str() {
            "to" => {
                let Some((x, v)) = call.target.as_deref().and_then(|p| msg_target(p, &names))
                else {
                    push(format!(
                        "{part}: аргумент to - только конструктор <X>Msg::.."
                    ));
                    continue;
                };
                let act = x == "Keymap" && v == "Act";
                if act && !act_input.contains(part) {
                    push(format!(
                        "{part} шлёт KeymapMsg::Act, а \"Вход действий\" - {}",
                        act_input.join(", ")
                    ));
                } else if services.contains(part) && !act {
                    push(format!("служба {part} шлёт {x}Msg::{v}"));
                }
                if input.contains(part) {
                    let module = ctx.module_path(part).unwrap_or_default();
                    if !in_dispatch(&site.file.local, module) {
                        push(format!(
                            "{part}: .to вне {module}/dispatch.rs и {module}/dispatch/"
                        ));
                    } else {
                        per_fn
                            .entry((part.clone(), rel.to_string(), call.func.clone()))
                            .or_default()
                            .push(call.line);
                    }
                }
                to.entry(part.clone())
                    .or_default()
                    .push((x, call.line, rel.to_string()));
            }
            "fact" => {
                let fact = call.target.as_ref().and_then(|p| {
                    let at = p.iter().position(|s| s == "Fact")?;
                    p.get(at + 1).cloned()
                });
                match fact {
                    None => push(format!("{part}: аргумент fact - только Fact::..")),
                    Some(_) if services.contains(part) => push(format!("служба {part} пишет факт")),
                    Some(v) => {
                        let owner = ctx.frozen.fact_owner(&v);
                        if owner.as_deref() != Some(part.as_str()) {
                            push(format!(
                                "{part} пишет Fact::{v}, владелец - {}",
                                owner.unwrap_or_default()
                            ));
                        }
                    }
                }
            }
            "ask" => {
                if input.contains(part) {
                    push(format!("{part}: ввод не спрашивает"));
                }
                if let Some(a) = &call.ask {
                    asks.entry(part.clone()).or_default().insert(a.clone());
                }
            }
            "update" | "answer" => {
                let constructor = |p: &Vec<String>| {
                    p.len() >= 2 && p[..p.len() - 1].iter().any(|s| s.ends_with("Answer"))
                };
                let target = call.target.as_ref().filter(|p| constructor(p));
                let Some(v) = target.and_then(|p| p.last().cloned()) else {
                    push(format!(
                        "{part}: ответ fx.{} - только конструктор <A>Answer::..",
                        call.method
                    ));
                    continue;
                };
                if call.method == "update" && !mid.contains(&v) && !any.contains(&v) {
                    push(format!("{part}: fx.update с последним ответом {v}"));
                }
                if call.method == "answer" && mid.contains(&v) {
                    push(format!("{part}: fx.answer с промежуточным ответом {v}"));
                }
                answers.entry(part.clone()).or_default().insert(v);
            }
            _ => {}
        }
    }
    for ((part, rel, func), lines) in &per_fn {
        if lines.len() > 1 && !several.contains(&format!("{part}::{func}")) {
            let text = format!("{part}::{func}: несколько .to, а в \"Ввод несколько\" её нет");
            found.push(Finding::new("К14", rel, lines[1], text));
        }
    }
    // Кто спрашивает `A`: `.ask::<A>()` и отправители вариантов `<A>Msg` с полем `Asker`.
    let mut askers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (who, targets) in &asks {
        for a in targets {
            askers.entry(a.clone()).or_default().insert(who.clone());
        }
    }
    for site in sites.iter().filter(|s| s.call.method == "to") {
        if let Some((x, v)) = site
            .call
            .target
            .as_deref()
            .and_then(|p| msg_target(p, &names))
            && msgs
                .get(&x)
                .and_then(|m| m.get(&v))
                .is_some_and(|f| f.iter().any(|t| t.contains("Asker")))
        {
            askers.entry(x).or_default().insert(site.part.clone());
        }
    }
    for site in sites.iter().filter(|s| s.call.method == "to") {
        let Some((x, v)) = site
            .call
            .target
            .as_deref()
            .and_then(|p| msg_target(p, &names))
        else {
            continue;
        };
        let Some(fields) = msgs.get(&x).and_then(|m| m.get(&v)) else {
            continue;
        };
        let ticket = fields.iter().any(|t| t.contains("Ticket"))
            && !fields.iter().any(|t| t.contains("Asker"));
        if ticket && !askers.get(&x).is_some_and(|a| a.contains(&site.part)) {
            let text = format!(
                "{} шлёт {x}Msg::{v} с билетом, а {x} не спрашивает",
                site.part
            );
            found.push(Finding::new("К14", &site.file.rel, site.call.line, text));
        }
    }
    let mut most = 0;
    for (part, list) in &to {
        if outside.contains(part) || services.contains(part) {
            continue;
        }
        let mut seen: Vec<&str> = Vec::new();
        let mut sorted = list.clone();
        sorted.sort_by(|a, b| (&a.2, a.1).cmp(&(&b.2, b.1)));
        for (x, at, rel) in &sorted {
            if services.contains(x) || x == part || seen.contains(&x.as_str()) {
                continue;
            }
            seen.push(x);
            if seen.len() == limit + 1 {
                let text = format!("{part}: адресатов больше {limit} ({})", seen.join(", "));
                found.push(Finding::new("К14", rel, *at, text));
            }
        }
        most = most.max(seen.len());
    }
    found.row(
        "К14",
        format!("наибольшее адресатов {most}"),
        format!("≤ {limit}; у служб 0"),
    );
    let leaves = leaves(ctx, &msgs, &asks, &answers, found);
    found.matrix = matrix(&to, &asks, &listens, &leaves, &services);
    architecture(ctx, found);
    bridges_check(ctx, &bridges, found);
    keyed_rows(ctx, found);
    fx_fields(ctx, found);
}

/// К14: `Fx` в поле структуры или варианта вне `app/` - эффекты мимо обработчика.
fn fx_fields(ctx: &Ctx, found: &mut Found) {
    struct Names(Vec<usize>);
    impl<'ast> Visit<'ast> for Names {
        fn visit_path_segment(&mut self, s: &'ast syn::PathSegment) {
            if s.ident == "Fx" {
                self.0.push(line(s.ident.span()));
            }
            visit::visit_path_segment(self, s);
        }
    }
    for (_, file) in ctx.model.pepe() {
        if file.local.starts_with("app/") {
            continue;
        }
        walk(&file.ast.items, file.test, &mut |item, test| {
            let fields: Vec<&syn::Field> = match item {
                Item::Struct(s) if !test => s.fields.iter().collect(),
                Item::Enum(e) if !test => e.variants.iter().flat_map(|v| &v.fields).collect(),
                _ => return,
            };
            for f in fields {
                let mut names = Names(Vec::new());
                names.visit_type(&f.ty);
                for at in names.0 {
                    let text = "Fx в поле: эффекты мимо обработчика".to_string();
                    found.push(Finding::new("К14", &file.rel, at, text));
                }
            }
        });
    }
}

/// Файл таблицы ввода модуля `module`: `dispatch.rs` и его подмодули по слоям `dispatch/*.rs`
/// (И104(е)).
fn in_dispatch(local: &str, module: &str) -> bool {
    let rest = local
        .strip_prefix(module)
        .and_then(|rest| rest.strip_prefix("/dispatch"));

    rest.is_some_and(|rest| {
        rest == ".rs"
            || rest
                .strip_prefix('/')
                .is_some_and(|file| file.ends_with(".rs"))
    })
}

/// Параметры функций `dispatch.rs` ввода: `&self`, `&T`, значения и ровно один `&mut Fx<Self>`.
fn dispatch_params(sig: &Signature, file: &File, found: &mut Found) {
    let mut fx = 0;
    for arg in &sig.inputs {
        match arg {
            FnArg::Receiver(r) if matches!(r.kind, syn::ReceiverKind::Reference(_, _, Some(_))) => {
                found.push(Finding::new(
                    "К14",
                    &file.rel,
                    line(r.span()),
                    format!("{}: &mut self в dispatch.rs", sig.ident),
                ));
            }
            FnArg::Typed(t) => {
                if let Type::Reference(r) = &*t.ty
                    && r.mutability.is_some()
                {
                    if last_ident(&r.elem).is_some_and(|n| n == "Fx") {
                        fx += 1;
                    } else {
                        let text = format!(
                            "{}: &mut {} в dispatch.rs",
                            sig.ident,
                            r.elem.to_token_stream()
                        );
                        found.push(Finding::new("К14", &file.rel, line(t.span()), text));
                    }
                }
            }
            _ => {}
        }
    }
    if fx > 1 {
        found.push(Finding::new(
            "К14",
            &file.rel,
            line(sig.span()),
            format!("{}: больше одного &mut Fx", sig.ident),
        ));
    }
}
