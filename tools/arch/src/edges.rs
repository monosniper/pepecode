//! К14: кто кому шлёт, вопросы, ответы, службы, ввод, слушатели.

use std::collections::{BTreeMap, BTreeSet};

use quote::ToTokens;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, FnArg, ImplItem, Item, Pat, Signature, Type};

use crate::leaves::{architecture, bridges_check, leaves, matrix, msg_enums};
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

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if is_fx(&call.receiver, &self.fx) {
            let method = call.method.to_string();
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
                method,
                line: line(call.method.span()),
                func: self.func.clone(),
                target: arg.and_then(path_of),
                ask,
            });
        }
        visit::visit_expr_method_call(self, call);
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

/// `<X>Msg::V` в пути: `X`, `V`.
fn msg_target(path: &[String]) -> Option<(String, String)> {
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
    let mut sites: Vec<Site> = Vec::new();
    let mut listens: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut bridges = Vec::new();
    for (_, file) in ctx.model.pepe() {
        let part = ctx.part(file);
        for (sig, block) in functions(file) {
            let fx = fx_params(&sig);
            if !fx.is_empty() {
                let mut v = Calls {
                    calls: Vec::new(),
                    fx,
                    func: sig.ident.to_string(),
                };
                v.visit_block(&block);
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
                && file.local
                    == format!("{}/dispatch.rs", ctx.module_path(part).unwrap_or_default())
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
                let Some((x, v)) = call.target.as_deref().and_then(msg_target) else {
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
                    let dispatch =
                        format!("{}/dispatch.rs", ctx.module_path(part).unwrap_or_default());
                    if site.file.local != dispatch {
                        push(format!("{part}: .to вне {dispatch}"));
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
                let Some(v) = call.target.as_ref().and_then(|p| p.last().cloned()) else {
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
        if let Some((x, v)) = site.call.target.as_deref().and_then(msg_target)
            && msgs
                .get(&x)
                .and_then(|m| m.get(&v))
                .is_some_and(|f| f.iter().any(|t| t.contains("Asker")))
        {
            askers.entry(x).or_default().insert(site.part.clone());
        }
    }
    for site in sites.iter().filter(|s| s.call.method == "to") {
        let Some((x, v)) = site.call.target.as_deref().and_then(msg_target) else {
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
