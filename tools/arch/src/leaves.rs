//! К19 (листья входа), матрицы К14/К19 для `ARCHITECTURE.md`, К16 (мосты).

use std::collections::{BTreeMap, BTreeSet};

use syn::spanned::Spanned;
use syn::{Expr, Item, Pat, Type};

use crate::model::{DefItem, File, Krate, Res, line, segs, walk};
use crate::{Ctx, Finding, Found};

/// Вход компонента: `enum <X>Msg` в `*/msg.rs` (ключ `X`) и перечисление `type Msg` у
/// `impl Component for C` (ключ `C`), где бы оно ни лежало: (ключ, файл, перечисление).
pub(crate) fn msg_roots(ctx: &Ctx) -> Vec<(String, usize, syn::ItemEnum)> {
    let mut out: Vec<(String, usize, syn::ItemEnum)> = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, file) in ctx.model.pepe() {
        walk(&file.ast.items, file.test, &mut |item, test| {
            if test {
                return;
            }
            match item {
                Item::Enum(e) if file.local.ends_with("msg.rs") => {
                    if let Some(x) = e.ident.to_string().strip_suffix("Msg")
                        && seen.insert((file.module.clone(), e.ident.to_string()))
                    {
                        out.push((x.to_string(), index, e.clone()));
                    }
                }
                Item::Impl(i)
                    if i.trait_.as_ref().is_some_and(|(p, _)| {
                        p.segments.last().is_some_and(|s| s.ident == "Component")
                    }) =>
                {
                    let Some(part) = crate::model::last_ident(&i.self_ty) else {
                        return;
                    };
                    for it in &i.items {
                        let syn::ImplItem::Type(t) = it else {
                            continue;
                        };
                        let Type::Path(p) = &t.ty else {
                            continue;
                        };
                        if t.ident != "Msg" {
                            continue;
                        }
                        let res = ctx.model.resolve(Krate::Pepe, &file.module, &segs(&p.path));
                        let Some(def) = ctx.model.def(&res) else {
                            continue;
                        };
                        let (DefItem::Enum(e), Res::Local(_, m, n)) = (&def.item, &res) else {
                            continue;
                        };
                        if seen.insert((m.clone(), n.clone())) {
                            out.push((part.clone(), def.file, e.clone()));
                        } else if let Some(slot) = out
                            .iter_mut()
                            .find(|(_, f, x)| *f == def.file && x.ident == e.ident)
                        {
                            slot.0 = part.clone();
                        }
                    }
                }
                _ => {}
            }
        });
    }
    out
}

/// Имя перечисления входа -> ключ компонента (`LangMsg` -> `Lang`, `Claude` -> `Talk`).
pub(crate) fn msg_names(ctx: &Ctx) -> BTreeMap<String, String> {
    msg_roots(ctx)
        .into_iter()
        .map(|(x, _, e)| (e.ident.to_string(), x))
        .collect()
}

/// Вход компонентов: ключ -> вариант -> типы полей текстом.
pub(crate) fn msg_enums(ctx: &Ctx) -> BTreeMap<String, BTreeMap<String, Vec<String>>> {
    let mut out = BTreeMap::new();
    for (x, _, e) in msg_roots(ctx) {
        let variants = e
            .variants
            .iter()
            .map(|v| {
                (
                    v.ident.to_string(),
                    v.fields
                        .iter()
                        .map(|f| crate::types::norm_ty(&f.ty))
                        .collect(),
                )
            })
            .collect();
        out.insert(x, variants);
    }
    out
}

/// К19: листья входа по компонентам; `Answered` - виды ответов спрошенных.
pub(crate) fn leaves(
    ctx: &Ctx,
    msgs: &BTreeMap<String, BTreeMap<String, Vec<String>>>,
    asks: &BTreeMap<String, BTreeSet<String>>,
    answers: &BTreeMap<String, BTreeSet<String>>,
    found: &mut Found,
) -> BTreeMap<String, (usize, Vec<String>)> {
    let max = ctx.frozen.number("Листьев входа");
    let mut shared: BTreeSet<String> = ctx.frozen.types.keys().cloned().collect();
    shared.extend(ctx.frozen.opaque.keys().cloned());
    let mut out = BTreeMap::new();
    for (x, index, e) in msg_roots(ctx) {
        let file = &ctx.model.files[index];
        let (mut total, mut detail) = (0, Vec::new());
        for v in &e.variants {
            let mut k = 1;
            if v.ident == "Answered" {
                let got: BTreeSet<&String> = asks
                    .get(&x)
                    .into_iter()
                    .flatten()
                    .filter_map(|a| answers.get(a))
                    .flatten()
                    .collect();
                k = got.len().max(1);
            } else {
                for f in &v.fields {
                    k += command(ctx, file, &f.ty, v.fields.len() == 1, &x, msgs, &shared)
                        .saturating_sub(1);
                }
            }
            total += k;
            if k > 1 {
                detail.push(format!("{}={k}", v.ident));
            }
        }
        if total > max {
            let text = format!(
                "у {x} листьев входа {total} > {max} ({})",
                detail.join(", ")
            );
            found.push(Finding::new("К19", &file.rel, line(e.ident.span()), text));
        }
        out.insert(x, (total, detail));
    }
    let most = out.values().map(|(n, _)| *n).max().unwrap_or(0);
    found.row(
        "К19",
        format!("наибольшее листьев {most}"),
        format!("≤ {max}"),
    );
    out
}

/// Листья поля: перечисление-команда входа `x` - число вариантов, иначе 1.
fn command(
    ctx: &Ctx,
    file: &File,
    ty: &Type,
    sole: bool,
    x: &str,
    msgs: &BTreeMap<String, BTreeMap<String, Vec<String>>>,
    shared: &BTreeSet<String>,
) -> usize {
    let Type::Path(p) = ty else {
        return 1;
    };
    let name = p
        .path
        .segments
        .last()
        .map(|s| s.ident.to_string())
        .unwrap_or_default();
    if shared.contains(&name) {
        return 1;
    }
    let res = ctx.model.resolve(Krate::Pepe, &file.module, &segs(&p.path));
    if !matches!(res, Res::Local(Krate::Pepe | Krate::Lib | Krate::Ui, ..)) {
        return 1;
    }
    let Some(def) = ctx.model.def(&res) else {
        return 1;
    };
    let DefItem::Enum(e) = &def.item else {
        return 1;
    };
    let elsewhere = msgs
        .iter()
        .filter(|(y, _)| *y != x)
        .any(|(_, vs)| vs.values().flatten().any(|t| mentions(t, &name)));
    if elsewhere {
        return 1;
    }
    let shapes: BTreeSet<String> = e
        .variants
        .iter()
        .map(|v| {
            v.fields
                .iter()
                .map(|f| crate::types::norm_ty(&f.ty))
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect();
    if sole || shapes.len() > 1 {
        e.variants.len()
    } else {
        1
    }
}

/// Упоминает ли тип текстом имя `name` целым словом.
fn mentions(ty: &str, name: &str) -> bool {
    ty.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|w| w == name)
}

pub(crate) fn matrix(
    to: &BTreeMap<String, Vec<(String, usize, String)>>,
    asks: &BTreeMap<String, BTreeSet<String>>,
    listens: &BTreeMap<String, BTreeSet<String>>,
    leaves: &BTreeMap<String, (usize, Vec<String>)>,
    services: &[String],
) -> String {
    let mut parts: BTreeSet<&String> = to.keys().collect();
    parts.extend(asks.keys());
    parts.extend(listens.keys());
    parts.extend(leaves.keys());
    let mut incoming: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (from, list) in to {
        for (x, ..) in list {
            incoming
                .entry(x.as_str())
                .or_default()
                .insert(from.as_str());
        }
    }
    let mut out = String::from(
        "| Компонент | Адресаты (К14) | Спрашивает | Слушает факты | Листьев входа (К19) | Отправители |\n|---|---|---|---|---|---|\n",
    );
    let join = |set: Vec<&str>| {
        if set.is_empty() {
            "-".to_string()
        } else {
            set.join(", ")
        }
    };
    for part in parts {
        let mut addr: Vec<&str> = to
            .get(part)
            .into_iter()
            .flatten()
            .map(|(x, ..)| x.as_str())
            .collect();
        addr.sort();
        addr.dedup();
        let shown: Vec<String> = addr
            .iter()
            .map(|x| {
                if services.iter().any(|s| s == x) {
                    format!("{x} (служба)")
                } else {
                    x.to_string()
                }
            })
            .collect();
        out.push_str(&format!(
            "| {part} | {} | {} | {} | {} | {} |\n",
            if shown.is_empty() {
                "-".into()
            } else {
                shown.join(", ")
            },
            join(
                asks.get(part)
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .collect()
            ),
            join(
                listens
                    .get(part)
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .collect()
            ),
            leaves
                .get(part)
                .map_or("-".into(), |(n, d)| if d.is_empty() {
                    n.to_string()
                } else {
                    format!("{n} ({})", d.join(", "))
                }),
            join(
                incoming
                    .get(part.as_str())
                    .into_iter()
                    .flatten()
                    .copied()
                    .collect()
            ),
        ));
    }
    out
}

pub const BEGIN: &str = "<!-- pepe-arch: матрицы -->";
pub const END: &str = "<!-- /pepe-arch -->";

/// Матрица в `ARCHITECTURE.md` между метками совпадает с выводом; меток нет - матрицу ещё не
/// вписывали (`--write-matrix` по заданию мастера), сверять не с чем.
pub(crate) fn architecture(ctx: &Ctx, found: &mut Found) {
    let text = ctx.read("ARCHITECTURE.md").unwrap_or_default();
    let block = text
        .split_once(BEGIN)
        .and_then(|(_, rest)| rest.split_once(END))
        .map(|(b, _)| b.trim());
    match block {
        Some(b) if b != found.matrix.trim() => {
            let at = text[..text.find(BEGIN).unwrap_or(0)].lines().count() + 1;
            found.push(Finding::new(
                "К14",
                "ARCHITECTURE.md",
                at,
                "матрица устарела: pepe-arch --write-matrix",
            ));
        }
        _ => {}
    }
}

/// К16: у моста `fx.legacy` строкой выше `// мост: Т<N>`, задача не слита (`DONE`) и не раньше первой
/// не слитой: задача вписывает себя в `DONE` строкой задания, и её мосты становятся ошибкой.
pub(crate) fn bridges_check(ctx: &Ctx, bridges: &[(&File, usize)], found: &mut Found) {
    let current = ctx.frozen.current();
    for (file, at) in bridges {
        let above = file
            .text
            .lines()
            .nth(at.saturating_sub(2))
            .unwrap_or("")
            .trim();
        let mut push = |text: String| found.push(Finding::new("К16", &file.rel, *at, text));
        let Some(label) = above.strip_prefix("// мост:").map(str::trim) else {
            push("мост без метки `// мост: Т<N>` строкой выше".into());
            continue;
        };
        if let Some(text) = label_error(ctx, current, label) {
            push(text);
        }
    }
    let limit = ctx.frozen.limit("К16");
    if bridges.len() > limit {
        found.push(Finding::new(
            "К16",
            "crates/pepe/src",
            0,
            format!("мостов {} > {limit}", bridges.len()),
        ));
    }
    found.count("К16", bridges.len(), false);
    found.row(
        "К16",
        format!("мостов {}", bridges.len()),
        format!("≤ {limit}"),
    );
}

/// Метка `Т<N>` моста или строки старого пути: задача есть в `ORDER`, не раньше первой не слитой и
/// не в `DONE`.
fn label_error(ctx: &Ctx, current: usize, label: &str) -> Option<String> {
    match ctx.frozen.order.iter().position(|t| t == label) {
        None => Some(format!("метка моста {label} - нет такой задачи")),
        Some(i) if i < current => {
            let now = ctx.frozen.order.get(current).cloned().unwrap_or_default();
            Some(format!(
                "метка моста {label} раньше первой не слитой задачи {now}"
            ))
        }
        Some(_) if ctx.frozen.done.iter().any(|d| d == label) => {
            Some(format!("метка моста {label} - задача слита"))
        }
        Some(_) => None,
    }
}

/// Таблица строк старого пути клавиш (И75).
const KEYED: &str = "crates/pepe/src/app/route/keys.rs";

/// К16 (И75): строки таблицы `App::keyed` - ветки верхнего `match` функции `keyed` и функций, которым
/// она отдаёт ветку целиком (`self.f(..)`, у `f` в `match` есть метка). Метка - комментарий
/// `мост: Т<N>[, Т<M>]` выше ветки, действует до следующей метки того же `match`; у каждой ветки,
/// кроме `_`/`Some(_)`/имени, - метка по правилам метки моста. Число строк - храповик "К16 keyed",
/// только вниз.
pub(crate) fn keyed_rows(ctx: &Ctx, found: &mut Found) {
    let Some(file) = ctx.model.by_rel(KEYED) else {
        found.count("К16 keyed", 0, false);
        return;
    };
    let lines: Vec<&str> = file.text.lines().collect();
    let mut fns: BTreeMap<String, &syn::ExprMatch> = BTreeMap::new();
    for item in &file.ast.items {
        let Item::Impl(i) = item else { continue };
        if !matches!(&*i.self_ty, Type::Path(p) if p.path.is_ident("App")) {
            continue;
        }
        for it in &i.items {
            if let syn::ImplItem::Fn(f) = it
                && let Some(m) = top_match(&f.block)
            {
                fns.insert(f.sig.ident.to_string(), m);
            }
        }
    }
    let labelled = |m: &syn::ExprMatch| {
        let (from, to) = (m.span().start().line, m.span().end().line);
        (from..to).any(|l| lines.get(l - 1).is_some_and(|t| label_of(t).is_some()))
    };
    let current = ctx.frozen.current();
    let mut rows = 0;
    let mut queue = vec!["keyed".to_string()];
    let mut seen = BTreeSet::new();
    while let Some(name) = queue.pop() {
        let Some(m) = fns.get(&name).copied() else {
            continue;
        };
        if !seen.insert(name) {
            continue;
        }
        let mut label: Option<String> = None;
        let mut after = m.expr.span().end().line;
        for arm in &m.arms {
            let at = arm.pat.span().start().line;
            for l in after + 1..at {
                if let Some(text) = lines.get(l - 1).and_then(|t| label_of(t)) {
                    label = Some(text.to_string());
                }
            }
            after = arm.body.span().end().line;
            if let Some(callee) = delegate(&arm.body)
                && fns.get(&callee).is_some_and(|m| labelled(m))
            {
                queue.push(callee);
                continue;
            }
            if loose(&arm.pat) {
                continue;
            }
            rows += 1;
            let mut push = |text: String| found.push(Finding::new("К16", &file.rel, at, text));
            let Some(label) = &label else {
                push("строка App::keyed без метки `// мост: Т<N>`".into());
                continue;
            };
            for task in label.split(',').map(str::trim) {
                if let Some(text) = label_error(ctx, current, task) {
                    push(format!("строка App::keyed: {text}"));
                }
            }
        }
    }
    found.count("К16 keyed", rows, false);
    found.row("К16", format!("строк App::keyed {rows}"), "только вниз");
}

/// Метка в строке-комментарии: текст после `мост:`.
fn label_of(line: &str) -> Option<&str> {
    let comment = line.trim().strip_prefix("//")?;
    comment.split_once("мост:").map(|(_, l)| l.trim())
}

/// `match` - хвост тела функции или её оператор верхнего уровня.
fn top_match(block: &syn::Block) -> Option<&syn::ExprMatch> {
    block.stmts.iter().find_map(|s| match s {
        syn::Stmt::Expr(Expr::Match(m), _) => Some(m),
        syn::Stmt::Local(l) => match l.init.as_ref().map(|i| &*i.expr) {
            Some(Expr::Match(m)) => Some(m),
            _ => None,
        },
        _ => None,
    })
}

/// Ветка отдаёт нажатие функции целиком: тело - `self.f(..)`.
fn delegate(body: &Expr) -> Option<String> {
    match body {
        Expr::MethodCall(c) if matches!(&*c.receiver, Expr::Path(p) if p.path.is_ident("self")) => {
            Some(c.method.to_string())
        }
        _ => None,
    }
}

/// Ветка "всё остальное": `_`, `Some(_)`, имя переменной.
fn loose(pat: &Pat) -> bool {
    match pat {
        Pat::Wild(_) => true,
        Pat::Ident(i) => {
            i.subpat.is_none() && i.ident.to_string().starts_with(|c: char| c.is_lowercase())
        }
        Pat::TupleStruct(t) => t.elems.len() == 1 && t.elems.iter().all(loose),
        _ => false,
    }
}
