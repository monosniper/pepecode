//! Счёт без типов: К1 (строки `app/`), К2 (функции `impl App`), К3 (поля `App`), К5 (варианты
//! `Effect`), К8 (длина функций), К9 (строки крейта), К17 (тест кадра).

use std::collections::BTreeSet;

use syn::spanned::Spanned;
use syn::{ImplItem, Item, TraitItem};

use crate::model::{File, is_test, last_ident, line, walk};
use crate::{Ctx, Finding, Found};

pub fn check(ctx: &Ctx, found: &mut Found) {
    app_lines(ctx, found);
    app_fns(ctx, found);
    app_fields(ctx, found);
    effect(ctx, found);
    long_fns(ctx, found);
    // К18: строки `route/`, `requests.rs`, `event.rs` - только вниз, к Т23 - 0.
    let route: usize = ctx
        .model
        .pepe()
        .filter(|(_, f)| {
            f.local.starts_with("app/route/")
                || f.local == "app/requests.rs"
                || f.local == "app/event.rs"
        })
        .map(|(_, f)| ctx.model.code_lines(f))
        .sum();
    found.count("К18 route", route, false);
    found.row(
        "К18",
        format!("строк route/, requests.rs, event.rs {route}"),
        "только вниз, 0 к Т23",
    );
    let total: usize = ctx.model.pepe().map(|(_, f)| ctx.model.code_lines(f)).sum();
    // К9 до Т23 - сообщение (переход держит оба пути); с Т23 - ошибка по итоговому числу мастера.
    let limit = ctx.frozen.limit("К9");
    let last = ctx.frozen.order.iter().position(|t| t == "Т23");
    let final_ = last.is_some_and(|t| ctx.frozen.current() >= t);
    if total > limit && final_ {
        found.push(Finding::new(
            "К9",
            "crates/pepe/src",
            0,
            format!("строк крейта {total} > {limit}"),
        ));
    }
    let value = match total > limit && !final_ {
        true => format!("{total} (сверх {limit}: до Т23 - сообщение, не ошибка)"),
        false => total.to_string(),
    };
    found.row("К9", value, format!("≤ {limit}"));
    let frame = ctx.model.pepe().any(|(_, f)| {
        f.local.starts_with("app/")
            && fns(f)
                .iter()
                .any(|(name, _, _)| name == "frame_without_input_makes_no_frame")
    });
    found.count("К17", usize::from(frame), true);
    found.row("К17", if frame { "есть" } else { "нет" }, "есть");
}

/// Функции файла: имя, строка начала подписи, строка конца тела, тестовая ли.
pub fn fns(file: &File) -> Vec<(String, usize, usize)> {
    fns_full(file)
        .into_iter()
        .map(|(n, a, b, _)| (n, a, b))
        .collect()
}

pub fn fns_full(file: &File) -> Vec<(String, usize, usize, bool)> {
    let mut out = Vec::new();
    walk(&file.ast.items, file.test, &mut |item, test| match item {
        Item::Fn(f) => out.push((
            f.sig.ident.to_string(),
            line(f.sig.span()),
            f.block.span().end().line,
            test,
        )),
        Item::Impl(i) => {
            for it in &i.items {
                if let ImplItem::Fn(f) = it {
                    let test = test || is_test(&f.attrs);
                    out.push((
                        f.sig.ident.to_string(),
                        line(f.sig.span()),
                        f.block.span().end().line,
                        test,
                    ));
                }
            }
        }
        Item::Trait(t) => {
            for it in &t.items {
                if let TraitItem::Fn(f) = it
                    && let Some(block) = &f.default
                {
                    let test = test || is_test(&f.attrs);
                    out.push((
                        f.sig.ident.to_string(),
                        line(f.sig.span()),
                        block.span().end().line,
                        test,
                    ));
                }
            }
        }
        _ => {}
    });
    out
}

fn app_lines(ctx: &Ctx, found: &mut Found) {
    let mut lines = 0;
    let mut dirs = BTreeSet::new();
    for (_, file) in ctx.model.pepe() {
        let Some(rest) = file.local.strip_prefix("app/") else {
            continue;
        };
        lines += ctx.model.code_lines(file);
        if let Some((dir, _)) = rest.split_once('/') {
            dirs.insert((format!("app/{dir}"), file.rel.clone()));
        }
    }
    let mut seen = BTreeSet::new();
    for (dir, rel) in dirs {
        if seen.insert(dir.clone()) {
            found
                .push(Finding::new("К1", &rel, 1, format!("подкаталог `{dir}` в app/")).keyed(dir));
        }
    }
    let limit = ctx.frozen.limit("К1");
    if !ctx.frozen.counts.contains_key("К1") && lines > limit {
        found.push(Finding::new(
            "К1",
            "crates/pepe/src/app",
            0,
            format!("строк app/ {lines} > {limit}"),
        ));
    }
    found.count("К1", lines, false);
    found.row("К1", lines, format!("≤ {limit}"));
}

fn app_fns(ctx: &Ctx, found: &mut Found) {
    let mut all = Vec::new();
    for (_, file) in ctx.model.pepe() {
        walk(&file.ast.items, file.test, &mut |item, test| {
            let Item::Impl(i) = item else {
                return;
            };
            let app = last_ident(&i.self_ty).is_some_and(|n| n == "App");
            let handler = i.trait_.as_ref().is_none_or(|(p, _)| {
                p.segments
                    .last()
                    .is_some_and(|s| s.ident == "ApplicationHandler")
            });
            if test || !app || !handler {
                return;
            }
            if !file.local.starts_with("app/") {
                let at = line(i.self_ty.span());
                found.push(Finding::new(
                    "К2",
                    &file.rel,
                    at,
                    "impl App вне crates/pepe/src/app/",
                ));
            }
            for it in &i.items {
                if let ImplItem::Fn(f) = it
                    && !is_test(&f.attrs)
                {
                    all.push((
                        file.rel.clone(),
                        line(f.sig.span()),
                        f.sig.ident.to_string(),
                    ));
                }
            }
        });
    }
    let limit = ctx.frozen.limit("К2");
    if !ctx.frozen.counts.contains_key("К2") {
        for (rel, at, name) in all.iter().skip(limit) {
            found.push(Finding::new(
                "К2",
                rel,
                *at,
                format!("функция `{name}` сверх {limit} в impl App"),
            ));
        }
    }
    found.count("К2", all.len(), false);
    found.row("К2", all.len(), format!("≤ {limit}"));
}

fn app_fields(ctx: &Ctx, found: &mut Found) {
    let want = &ctx.frozen.app_fields;
    for (_, file) in ctx.model.pepe() {
        if !file.local.starts_with("app/") {
            continue;
        }
        walk(&file.ast.items, file.test, &mut |item, test| {
            let Item::Struct(s) = item else {
                return;
            };
            if test || s.ident != "App" {
                return;
            }
            let mut names = Vec::new();
            for field in &s.fields {
                let Some(ident) = &field.ident else {
                    continue;
                };
                let name = ident.to_string();
                if !want.contains(&name) {
                    let text = format!("поле App `{name}` не из {}", want.join(", "));
                    found.push(
                        Finding::new("К3", &file.rel, line(ident.span()), text)
                            .keyed(format!("App.{name}")),
                    );
                }
                names.push(name);
            }
            for name in want.iter().filter(|w| !names.contains(w)) {
                let text = format!("у App нет поля `{name}`");
                found.push(
                    Finding::new("К3", &file.rel, line(s.ident.span()), text)
                        .keyed(format!("App.{name}")),
                );
            }
            found.row("К3", names.len(), format!("ровно {}", want.join(", ")));
        });
    }
}

fn effect(ctx: &Ctx, found: &mut Found) {
    let Some(place) = ctx.frozen.places.get("Effect") else {
        return;
    };
    let six: Vec<String> = ctx.frozen.names("Effect");
    let rel = format!("crates/pepe/src/{place}");
    let Some(file) = ctx.model.by_rel(&rel) else {
        found.row("К5", 0, format!("ровно {}", six.len()));
        return;
    };
    let mut extra = Vec::new();
    let mut total = 0;
    walk(&file.ast.items, file.test, &mut |item, test| {
        if let Item::Enum(e) = item
            && !test
            && e.ident == "Effect"
        {
            total = e.variants.len();
            for v in &e.variants {
                if !six.contains(&v.ident.to_string()) {
                    extra.push((line(v.ident.span()), v.ident.to_string()));
                }
            }
        }
    });
    if !ctx.frozen.counts.contains_key("К5") {
        for (at, name) in &extra {
            found.push(Finding::new(
                "К5",
                &rel,
                *at,
                format!("вариант Effect::{name} не из шести 3.11"),
            ));
        }
    }
    found.count("К5", extra.len(), false);
    found.row(
        "К5",
        format!("{total} (сверх шести {})", extra.len()),
        format!("ровно {}", six.len()),
    );
}

fn long_fns(ctx: &Ctx, found: &mut Found) {
    let limit = ctx.frozen.limit("К8");
    let mut long = Vec::new();
    for (_, file) in ctx.model.pepe() {
        for (name, start, end, test) in fns_full(file) {
            let len = end + 1 - start;
            if !test && len > limit {
                long.push((
                    format!("{}::{name}", file.local),
                    file.rel.clone(),
                    start,
                    len,
                ));
            }
        }
    }
    for (key, rel, at, len) in &long {
        if !ctx.frozen.long.contains(key) {
            found.push(Finding::new(
                "К8",
                rel,
                *at,
                format!("функция `{key}` {len} строк > {limit}"),
            ));
        }
    }
    for key in &ctx.frozen.long {
        if !long.iter().any(|(k, ..)| k == key) {
            let text = format!("`{key}` не длиннее {limit} - убери из LONG (сократи список)");
            found.push(Finding::new("К18", "tools/arch/src/frozen.rs", 0, text));
        }
    }
    found.row(
        "К8",
        long.len(),
        format!("≤ {} (список LONG)", ctx.frozen.long.len()),
    );
}
