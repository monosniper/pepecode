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

/// Строка таблицы мостов: имя моста и записи протокола на его месте (глубина от 0), `slot` -
/// место детей моста (`- ..`); нет места - дети моста (внутренность старого пути) не сверяются.
#[derive(Clone, Debug)]
pub struct Bridge {
    pub name: String,
    pub nodes: Vec<Node>,
    pub slot: Option<usize>,
}

/// Таблица мостов из строк документации константы трассы: `- legacy("имя")` и под ней записи
/// протокола с отступом, `- ..` - дети моста; ошибки - (номер строки документации, что).
pub fn bridges(doc: &[String]) -> (Vec<Bridge>, Vec<(usize, String)>) {
    let (mut out, mut errors): (Vec<Bridge>, _) = (Vec::new(), Vec::new());
    for (i, raw) in doc.iter().enumerate() {
        let raw = raw.strip_prefix(' ').unwrap_or(raw);
        if !raw.trim_start().starts_with("- ") {
            continue;
        }
        let depth = (raw.len() - raw.trim_start().len()) / 2;
        if raw.trim() == "- .." {
            match out.last_mut() {
                Some(b) if depth > 0 && b.slot.is_none() => {
                    b.slot = Some(b.nodes.len());
                    b.nodes.push(Node {
                        depth: depth - 1,
                        kind: "..".into(),
                        args: Vec::new(),
                    });
                }
                _ => errors.push((i, "`- ..` вне строки моста или второй раз".into())),
            }
            continue;
        }
        match parse_line(raw) {
            Ok(node) if node.depth == 0 && node.kind == "legacy" => out.push(Bridge {
                name: node.args[0].clone(),
                nodes: Vec::new(),
                slot: None,
            }),
            Ok(node) if node.depth > 0 && node.kind != "legacy" && !out.is_empty() => {
                if let Some(b) = out.last_mut() {
                    b.nodes.push(Node {
                        depth: node.depth - 1,
                        ..node
                    });
                }
            }
            Ok(_) => errors.push((
                i,
                "строка моста: `- legacy(..)`, под ней записи протокола".into(),
            )),
            Err(e) => errors.push((i, format!("строка моста: {e}"))),
        }
    }
    (out, errors)
}

/// Получатель записи: его эффекты - дети записи.
fn receiver(node: &Node) -> Option<&str> {
    match node.kind.as_str() {
        "to" => node.args.get(1).map(String::as_str),
        "reply" | "deadline" => node.args.first().map(String::as_str),
        _ => None,
    }
}

/// Запись с детьми.
struct Tree {
    node: Node,
    at: usize,
    kids: Vec<Tree>,
}

/// Записи списком -> деревья (номер записи сохранён).
fn trees(nodes: &[Node]) -> Vec<Tree> {
    fn take(nodes: &[Node], i: &mut usize, depth: usize) -> Vec<Tree> {
        let mut out = Vec::new();
        while *i < nodes.len() && nodes[*i].depth == depth {
            let at = *i;
            *i += 1;
            let kids = take(nodes, i, depth + 1);
            out.push(Tree {
                node: nodes[at].clone(),
                at,
                kids,
            });
        }
        out
    }
    let mut i = 0;
    let mut out = Vec::new();
    while i < nodes.len() {
        let depth = nodes[i].depth;
        out.extend(take(nodes, &mut i, depth));
    }
    out
}

fn flatten(trees: &[Tree], depth: usize, out: &mut Vec<Node>) {
    for t in trees {
        out.push(Node {
            depth,
            ..t.node.clone()
        });
        flatten(&t.kids, depth + 1, out);
    }
}

struct Expand<'a> {
    table: &'a [Bridge],
    total: Vec<(String, usize)>,
    seen: Vec<String>,
    errors: Vec<(usize, String)>,
}

impl Expand<'_> {
    /// Деревья `list` с мостами, заменёнными строками таблицы; `parent` - запись над ними.
    fn trees(&mut self, list: Vec<Tree>, parent: Option<&Node>) -> Vec<Tree> {
        let mut out = Vec::new();
        for mut t in list {
            if t.node.kind != "legacy" {
                let node = t.node.clone();
                t.kids = self.trees(t.kids, Some(&node));
                out.push(t);
                continue;
            }
            let name = t.node.args[0].clone();
            let mine: Vec<&Bridge> = self.table.iter().filter(|b| b.name == name).collect();
            let k = self.seen.iter().filter(|s| **s == name).count();
            self.seen.push(name.clone());
            let total = self
                .total
                .iter()
                .find(|(n, _)| *n == name)
                .map_or(0, |(_, c)| *c);
            let entry = match mine.len() {
                0 => {
                    let text = format!("legacy(\"{name}\") без строки в таблице мостов");
                    self.errors.push((t.at, text));
                    None
                }
                1 => Some(mine[0]),
                n => {
                    if k == 0 && n != total {
                        let text = format!("legacy(\"{name}\"): строк таблицы {n}, мостов {total}");
                        self.errors.push((t.at, text));
                    }
                    mine.get(k).copied()
                }
            };
            let node = t.node.clone();
            let kids = self.trees(t.kids, Some(&node));
            let Some(b) = entry else {
                continue;
            };
            let mut frag = trees(&b.nodes);
            let mut kids = Some(kids);
            // `..` в начале строки: дети моста - от получателя записи над мостом.
            place(&mut frag, parent, &mut kids);
            out.extend(frag);
        }
        out
    }
}

/// Ставит дети моста на место `..`; у прямых детей отправитель `Цикл` - получатель записи над `..`.
fn place(frag: &mut Vec<Tree>, above: Option<&Node>, kids: &mut Option<Vec<Tree>>) {
    let Some(i) = frag.iter().position(|t| t.node.kind == "..") else {
        for t in frag.iter_mut() {
            let node = t.node.clone();
            place(&mut t.kids, Some(&node), kids);
        }
        return;
    };
    let mut list = kids.take().unwrap_or_default();
    let r = above.and_then(receiver).map(String::from);
    for t in &mut list {
        if let Some(r) = &r
            && t.node.args.first().is_some_and(|a| a == "Цикл")
        {
            t.node.args[0] = r.clone();
        }
    }
    frag.splice(i..=i, list);
}

/// Нынешняя трасса -> целевая: каждый `legacy` заменён записями своей строки таблицы (дети моста -
/// на место `..`, отправитель `Цикл` у них - получатель записи над `..`; без `..` - отброшены).
/// Ошибки - (номер записи, что).
pub fn expand(nodes: &[Node], table: &[Bridge]) -> (Vec<Node>, Vec<(usize, String)>) {
    let mut total: Vec<(String, usize)> = Vec::new();
    for n in nodes.iter().filter(|n| n.kind == "legacy") {
        match total.iter_mut().find(|(name, _)| *name == n.args[0]) {
            Some((_, c)) => *c += 1,
            None => total.push((n.args[0].clone(), 1)),
        }
    }
    let mut e = Expand {
        table,
        total,
        seen: Vec::new(),
        errors: Vec::new(),
    };
    let done = e.trees(trees(nodes), None);
    for b in table {
        if !e.seen.contains(&b.name) {
            let text = format!(
                "строка таблицы мостов legacy(\"{}\") без моста в трассе",
                b.name
            );
            e.errors.push((0, text));
        }
    }
    let mut out = Vec::new();
    flatten(&done, 0, &mut out);
    (out, e.errors)
}

/// Имена до деления (`Lang` -> `Parse`, ...): `SYNONYMS` в `frozen.rs`.
fn same_name(have: &str, want: &str, synonyms: &[(String, String)]) -> bool {
    have == want || synonyms.iter().any(|(a, b)| a == have && b == want)
}

/// Первая запись, где трассы расходятся: (номер, нынешняя, протокола).
fn differ(
    have: &[Node],
    want: &[Node],
    synonyms: &[(String, String)],
) -> Option<(usize, String, String)> {
    let show = |n: Option<&Node>| {
        n.map_or("-".to_string(), |n| {
            let args: Vec<String> = n.args.iter().map(|a| a.to_string()).collect();
            format!("{}{}({})", "  ".repeat(n.depth), n.kind, args.join(", "))
        })
    };
    let eq = |a: &Node, b: &Node| {
        a.depth == b.depth
            && a.kind == b.kind
            && a.args.len() == b.args.len()
            && a.args
                .iter()
                .zip(&b.args)
                .all(|(x, y)| same_name(x, y, synonyms))
    };
    (0..have.len().max(want.len()))
        .find(|&i| !matches!((have.get(i), want.get(i)), (Some(a), Some(b)) if eq(a, b)))
        .map(|i| (i, show(have.get(i)), show(want.get(i))))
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
    found.row(
        "К11",
        format!("{present} из {}", ctx.frozen.chains.len()),
        ctx.frozen.chains.len(),
    );
    found.row(
        "К16",
        format!("legacy( в сценариях {legacy}"),
        "по сценарию только вниз, 0 к Т23",
    );
}

/// Строки документации элемента и строка первой из них.
fn doc(attrs: &[syn::Attribute]) -> (Vec<String>, usize) {
    let mut lines = Vec::new();
    let mut first = 0;
    for a in attrs {
        if let syn::Meta::NameValue(nv) = &a.meta
            && nv.path.is_ident("doc")
            && let Expr::Lit(l) = &nv.value
            && let Lit::Str(s) = &l.lit
        {
            if lines.is_empty() {
                first = line(a.span());
            }
            lines.push(s.value());
        }
    }
    (lines, first)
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
                let at = line(c.ident.span());
                consts.push((c.ident.to_string(), s.value(), at, doc(&c.attrs)));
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
    let synonyms = &ctx.frozen.synonyms;
    for (k, (name, text, at, (doc, doc_at))) in consts.iter().enumerate() {
        let (nodes, errors) = parse(text);
        for (i, e) in errors {
            found.push(Finding::new("К11", rel, at + i, format!("{name}: {e}")));
        }
        let owner = |f: &str| ctx.frozen.fact_owner(f);
        for (i, e) in rules(&nodes, &owner) {
            found.push(Finding::new("К11", rel, at + i, format!("{name}: {e}")));
        }
        let lines: Vec<usize> = (text.lines().enumerate())
            .filter(|(_, l)| !l.trim().is_empty())
            .map(|(i, _)| at + i)
            .collect();
        let line_of = |i: usize| lines.get(i).copied().unwrap_or(*at);
        // К16 (3.12): `legacy(` в сценарии - храповик по файлу сценария, только вниз.
        for (i, n) in nodes.iter().enumerate() {
            if n.kind == "legacy" {
                legacy += 1;
                let text = format!("{name}: legacy(\"{}\") в сценарии", n.args[0]);
                found.push(Finding::new("К16", rel, line_of(i), text));
            }
        }
        let (table, errors) = bridges(doc);
        for (i, e) in errors {
            found.push(Finding::new("К11", rel, doc_at + i, format!("{name}: {e}")));
        }
        let (target, errors) = expand(&nodes, &table);
        for (i, e) in errors {
            found.push(Finding::new("К11", rel, line_of(i), format!("{name}: {e}")));
        }
        if let Some((_, _, body)) = traces.get(k)
            && let Some((i, have, want)) = differ(&target, &parse(body).0, synonyms)
        {
            let text = format!(
                "{name} (мосты заменены строками таблицы) не равна трассе {} протокола {chain}: запись {} `{}` вместо `{}`",
                k + 1,
                i + 1,
                have.trim(),
                want.trim()
            );
            found.push(Finding::new("К11", rel, *at, text).keyed(format!("{rel}::{name}")));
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
