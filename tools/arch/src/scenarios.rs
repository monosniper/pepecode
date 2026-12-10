//! Сценарии: К10 (тест сброса у каждого компонента), К11 (`scenarios/c<N>.rs` по цепочкам, `TRACE` -
//! трасса протокола), грамматика трассы 3.12 (её же проверяет `pepe-arch protocols`).

use std::collections::BTreeSet;

use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Expr, Item, Lit};

use crate::access::absolute;
use crate::model::{File, last_ident, line, use_paths, walk};
use crate::{Ctx, Finding, Found};

/// Запись трассы: глубина, вид, аргументы (`to(A, B, "V")` -> `["A", "B", "V"]`).
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub depth: usize,
    pub kind: String,
    pub args: Vec<String>,
}

impl Node {
    /// Кто пишет запись (отправитель, владелец потока, упавший).
    pub fn sender(&self) -> &str {
        self.args.first().map_or("", String::as_str)
    }
}

const KINDS: &[(&str, usize)] = &[
    ("to", 3),
    ("fact", 2),
    ("spawn", 2),
    ("reply", 2),
    ("panic", 1),
    ("window", 2),
    ("paint", 2),
    ("deadline", 2),
    ("legacy", 1),
];

/// Разбор строки `- вид(аргументы)` с отступом 2 пробела на уровень.
pub fn parse_line(raw: &str) -> Result<Node, String> {
    let indent = raw.len() - raw.trim_start().len();
    let body = raw
        .trim()
        .strip_prefix("- ")
        .ok_or("не запись списка")?
        .trim();
    if !indent.is_multiple_of(2) {
        return Err("отступ не кратен 2".into());
    }
    let (kind, rest) = body.split_once('(').ok_or("нет `(`")?;
    let inner = rest.strip_suffix(')').ok_or("нет `)` в конце")?;
    let &(_, arity) = KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .ok_or(format!("нет записи `{kind}`"))?;
    let args: Vec<String> = inner.split(", ").map(|a| a.trim().to_string()).collect();
    if args.len() != arity {
        return Err(format!("{kind}: аргументов {} вместо {arity}", args.len()));
    }
    for (i, a) in args.iter().enumerate() {
        let quoted = a.len() >= 2 && a.starts_with('"') && a.ends_with('"');
        let name_arg = kind == "legacy" || i + 1 == arity && kind != "panic";
        if name_arg != quoted || (!quoted && !a.chars().all(|c| c.is_alphanumeric() || c == '_')) {
            return Err(format!("{kind}: аргумент {a}"));
        }
    }
    let args = args
        .into_iter()
        .map(|a| a.trim_matches('"').to_string())
        .collect();
    Ok(Node {
        depth: indent / 2,
        kind: kind.to_string(),
        args,
    })
}

/// Трасса текстом (строки `- ..`) -> записи; ошибки - (номер строки от 0, что).
pub fn parse(text: &str) -> (Vec<Node>, Vec<(usize, String)>) {
    let (mut nodes, mut errors) = (Vec::new(), Vec::new());
    for (i, raw) in text.lines().enumerate() {
        if raw.trim().is_empty() {
            continue;
        }
        match parse_line(raw) {
            Ok(node) => {
                let parent = nodes.last().map_or(0, |n: &Node| n.depth + 1);
                if node.depth > parent {
                    errors.push((i, "отступ больше уровня".to_string()));
                }
                nodes.push(node);
            }
            Err(e) => errors.push((i, format!("не запись трассы 3.12: {e}"))),
        }
    }
    (nodes, errors)
}

/// Правила дерева 3.12: дети `to(.., B, ..)`, `reply(B, ..)`, `deadline(B, ..)` шлёт `B`; `deadline` -
/// корень; `spawn`/`window`/`paint` не корень; факт пишет владелец; ответ - после вопроса.
pub fn rules(nodes: &[Node], owner: &dyn Fn(&str) -> Option<String>) -> Vec<(usize, String)> {
    let mut errors = Vec::new();
    let mut stack: Vec<&Node> = Vec::new();
    let mut asked = BTreeSet::new();
    for (i, node) in nodes.iter().enumerate() {
        stack.truncate(node.depth);
        let a = &node.args;
        match node.kind.as_str() {
            "deadline" if node.depth > 0 => {
                errors.push((i, "deadline - только корень (3.12)".into()))
            }
            "spawn" | "window" | "paint" if node.depth == 0 => {
                errors.push((i, "эффект в корне без события (3.12)".into()));
            }
            "fact" => {
                if let Some(o) = owner(&a[1])
                    && o != a[0]
                {
                    errors.push((i, format!("факт {} пишет {o}, не {}", a[1], a[0])));
                }
            }
            "to" => {
                if a[2] == "Answered" && !asked.contains(&(a[1].clone(), a[0].clone())) {
                    errors.push((i, format!("ответ {} -> {} без вопроса выше", a[0], a[1])));
                }
                asked.insert((a[0].clone(), a[1].clone()));
            }
            _ => {}
        }
        if let Some(parent) = stack.last() {
            let receiver = match parent.kind.as_str() {
                "to" => Some(parent.args[1].as_str()),
                "reply" | "deadline" => Some(parent.args[0].as_str()),
                _ => None,
            };
            if let Some(r) = receiver
                && r != "Цикл"
                && node.kind != "legacy"
                && node.sender() != r
            {
                errors.push((
                    i,
                    format!("{} - не получатель записи выше ({r})", node.sender()),
                ));
            }
        }
        stack.push(node);
    }
    errors
}

/// Трассы протокола: заголовок `Трасса ...` и строки списка под ним.
pub fn protocol_traces(text: &str) -> Vec<(usize, String, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (i, head) in lines.iter().enumerate() {
        if !head.starts_with("Трасса") {
            continue;
        }
        let body: Vec<&str> = lines[i + 1..]
            .iter()
            .take_while(|l| l.trim_start().starts_with("- "))
            .copied()
            .collect();
        out.push((i + 1, head.to_string(), body.join("\n")));
    }
    out
}

fn same(a: &[Node], b: &[Node]) -> bool {
    a == b
}

pub fn check(ctx: &Ctx, found: &mut Found) {
    reset_tests(ctx, found);
    let mut present = 0;
    let mut legacy = 0;
    for chain in &ctx.frozen.chains {
        let rel = format!("crates/pepe/src/scenarios/{}.rs", chain.to_lowercase());
        let Some(file) = ctx.model.by_rel(&rel) else {
            continue;
        };
        present += 1;
        let protocol = ctx
            .read(&format!("docs/protocols/{chain}.md"))
            .unwrap_or_default();
        legacy += scenario(ctx, file, chain, &protocol, found);
    }
    found.count("К11", present, true);
    found.count("К16с", legacy, false);
    found.row(
        "К11",
        format!("{present} из {}", ctx.frozen.chains.len()),
        ctx.frozen.chains.len(),
    );
    found.row(
        "К16",
        format!("legacy( в сценариях {legacy}"),
        "только вниз, 0 к Т23",
    );
}

#[derive(Default)]
struct Calls {
    /// Имя вызова -> имена путей-аргументов.
    calls: Vec<(String, Vec<String>, usize)>,
}

impl<'ast> Visit<'ast> for Calls {
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        for e in crate::model::macro_exprs(m) {
            Visit::visit_expr(self, &e);
        }
    }

    fn visit_expr_method_call(&mut self, c: &'ast syn::ExprMethodCall) {
        let args = c.args.iter().filter_map(arg_path).collect();
        self.calls
            .push((c.method.to_string(), args, line(c.method.span())));
        visit::visit_expr_method_call(self, c);
    }

    fn visit_expr_call(&mut self, c: &'ast syn::ExprCall) {
        if let Expr::Path(p) = &*c.func
            && let Some(last) = p.path.segments.last()
        {
            let args = c.args.iter().filter_map(arg_path).collect();
            self.calls
                .push((last.ident.to_string(), args, line(p.span())));
        }
        visit::visit_expr_call(self, c);
    }
}

fn arg_path(e: &Expr) -> Option<String> {
    match e {
        Expr::Path(p) => Some(crate::model::segs(&p.path).join("::")),
        Expr::Call(c) => arg_path(&c.func),
        Expr::Reference(r) => arg_path(&r.expr),
        _ => None,
    }
}

/// Сценарий цепочки; возвращает число `legacy(` в его трассах.
fn scenario(ctx: &Ctx, file: &File, chain: &str, protocol: &str, found: &mut Found) -> usize {
    let rel = file.rel.as_str();
    let traces = protocol_traces(protocol);
    let mut consts = Vec::new();
    let mut tests: Vec<Calls> = Vec::new();
    let mut all = Calls::default();
    walk(&file.ast.items, false, &mut |item, _| match item {
        Item::Const(c) if c.ident.to_string().starts_with("TRACE") => {
            if let Expr::Lit(l) = &*c.expr
                && let Lit::Str(s) = &l.lit
            {
                consts.push((c.ident.to_string(), s.value(), line(c.ident.span())));
            }
        }
        Item::Fn(f) => {
            let mut calls = Calls::default();
            calls.visit_block(&f.block);
            all.calls.extend(calls.calls.iter().cloned());
            if f.attrs.iter().any(|a| a.path().is_ident("test")) {
                tests.push(calls);
            }
        }
        Item::Use(u) => {
            for p in use_paths(&u.tree) {
                if !allowed_use(ctx, file, &p) {
                    let text = format!(
                        "сценарий импортирует {} - только msg, view, app::harness",
                        p.join("::")
                    );
                    found.push(Finding::new("К11", rel, line(u.span()), text));
                }
            }
        }
        _ => {}
    });
    let want: Vec<String> = if traces.len() == 1 {
        vec!["TRACE".into()]
    } else {
        (1..=traces.len()).map(|k| format!("TRACE_{k}")).collect()
    };
    let have: Vec<&String> = consts.iter().map(|(n, ..)| n).collect();
    if have.iter().map(|s| s.as_str()).collect::<Vec<_>>()
        != want.iter().map(String::as_str).collect::<Vec<_>>()
    {
        let text = format!(
            "{chain}: трассы {} вместо {} (трасс протокола {})",
            join(&have),
            want.join(", "),
            traces.len()
        );
        found.push(Finding::new("К11", rel, 1, text));
    }
    let mut legacy = 0;
    for (k, (name, text, at)) in consts.iter().enumerate() {
        let (nodes, errors) = parse(text);
        for (i, e) in errors {
            found.push(Finding::new("К11", rel, at + i, format!("{name}: {e}")));
        }
        let owner = |f: &str| ctx.frozen.fact_owner(f);
        for (i, e) in rules(&nodes, &owner) {
            found.push(Finding::new("К11", rel, at + i, format!("{name}: {e}")));
        }
        let bridges = nodes.iter().filter(|n| n.kind == "legacy").count();
        legacy += bridges;
        if bridges == 0
            && let Some((_, _, body)) = traces.get(k)
            && !same(&nodes, &parse(body).0)
        {
            let text = format!(
                "{name} без legacy не равна трассе {} протокола {chain}",
                k + 1
            );
            found.push(Finding::new("К11", rel, *at, text));
        }
        let tested = tests.iter().any(|t| {
            t.calls
                .iter()
                .any(|(m, args, _)| m == "expect_trace" && args.contains(name))
        });
        if !tested {
            found.push(Finding::new(
                "К11",
                rel,
                *at,
                format!("{name}: нет #[test] с expect_trace({name})"),
            ));
        }
    }
    for need in ["late_reply", "panic_in"] {
        if !all.calls.iter().any(|(m, ..)| m == need) {
            found.push(Finding::new("К11", rel, 1, format!("{chain}: нет {need}")));
        }
    }
    legacy
}

fn join(names: &[&String]) -> String {
    if names.is_empty() {
        "-".into()
    } else {
        names
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn allowed_use(ctx: &Ctx, file: &File, path: &[String]) -> bool {
    let Some(abs) = absolute(file, path) else {
        return false;
    };
    let joined = abs.join("/");
    if joined == "app/harness" || joined.starts_with("app/harness/") {
        return true;
    }
    ctx.frozen.modules.iter().any(|(_, m)| {
        ["msg", "view"].iter().any(|leaf| {
            let p = format!("{m}/{leaf}");
            joined == p || joined.starts_with(&format!("{p}/"))
        })
    })
}

/// К10: у компонента с `impl Component` - тест `reset_after_panic_*` с `panic_in(Part::<Имя>, ..)`.
fn reset_tests(ctx: &Ctx, found: &mut Found) {
    let components = ctx.frozen.components();
    let mut impls = Vec::new();
    let mut covered = BTreeSet::new();
    for (_, file) in ctx.model.pepe() {
        walk(&file.ast.items, file.test, &mut |item, test| match item {
            Item::Impl(i) if !test => {
                let component = i.trait_.as_ref().is_some_and(|(p, _)| {
                    p.segments.last().is_some_and(|s| s.ident == "Component")
                });
                let name = last_ident(&i.self_ty).unwrap_or_default();
                if component && components.contains(&name) {
                    impls.push((name, file.rel.clone(), line(i.self_ty.span())));
                }
            }
            Item::Fn(f) if test && f.sig.ident.to_string().starts_with("reset_after_panic_") => {
                let Some(part) = ctx.part(file) else {
                    return;
                };
                let mut calls = Calls::default();
                calls.visit_block(&f.block);
                let want = format!("Part::{part}");
                if calls
                    .calls
                    .iter()
                    .any(|(m, args, _)| m == "panic_in" && args.first() == Some(&want))
                {
                    covered.insert(part);
                }
            }
            _ => {}
        });
    }
    let mut done = 0;
    for (name, rel, at) in &impls {
        if covered.contains(name) {
            done += 1;
        } else {
            let text =
                format!("{name}: нет теста reset_after_panic_* с panic_in(Part::{name}, ..)");
            found.push(Finding::new("К10", rel, *at, text).keyed(name.clone()));
        }
    }
    found.count("К10", done, true);
    found.row("К10", format!("{done} из {}", components.len()), "у всех");
}
