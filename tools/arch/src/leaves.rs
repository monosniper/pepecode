//! К19 (листья входа), матрицы К14/К19 для `ARCHITECTURE.md`, К16 (мосты).

use std::collections::{BTreeMap, BTreeSet};

use syn::{Item, Type};

use crate::model::{DefItem, File, Krate, Res, line, segs, walk};
use crate::{Ctx, Finding, Found};

/// `enum <X>Msg` в `msg.rs`: `X` -> вариант -> типы полей текстом.
pub(crate) fn msg_enums(ctx: &Ctx) -> BTreeMap<String, BTreeMap<String, Vec<String>>> {
    let mut out = BTreeMap::new();
    for (_, file) in ctx.model.pepe() {
        if !file.local.ends_with("msg.rs") {
            continue;
        }
        walk(&file.ast.items, file.test, &mut |item, test| {
            if let Item::Enum(e) = item
                && !test
                && let Some(x) = e.ident.to_string().strip_suffix("Msg")
            {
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
                out.insert(x.to_string(), variants);
            }
        });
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
    for (_, file) in ctx.model.pepe() {
        if !file.local.ends_with("msg.rs") {
            continue;
        }
        walk(&file.ast.items, file.test, &mut |item, test| {
            let Item::Enum(e) = item else {
                return;
            };
            let Some(x) = e.ident.to_string().strip_suffix("Msg").map(String::from) else {
                return;
            };
            if test {
                return;
            }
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
        });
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
    if !matches!(res, Res::Local(Krate::Pepe | Krate::Ui, ..)) {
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

/// К16: у моста `fx.legacy` строкой выше `// мост: Т<N>`, задача позже текущей и не слита.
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
        match ctx.frozen.order.iter().position(|t| t == label) {
            None => push(format!("метка моста {label} - нет такой задачи")),
            Some(i) if i <= current => {
                let now = ctx.frozen.order.get(current).cloned().unwrap_or_default();
                push(format!("метка моста {label} не позже текущей задачи {now}"));
            }
            Some(_) if ctx.frozen.done.iter().any(|d| d == label) => {
                push(format!("метка моста {label} - задача слита"))
            }
            Some(_) => {}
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
