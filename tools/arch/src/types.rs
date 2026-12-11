//! К12: заморозка 3.11 в коде (типы на своих местах, `Measure`, `components!`, `type Answer`).

use proc_macro2::TokenTree;
use quote::ToTokens;
use syn::spanned::Spanned;
use syn::visit_mut::{self, VisitMut};
use syn::{Fields as SynFields, GenericArgument, ImplItem, Item, PathArguments, Type};

use crate::load::{Fields, Spec};
use crate::model::{File, is_test, last_ident, line, walk};
use crate::{Ctx, Finding, Found};

struct DropLifetimes;

impl VisitMut for DropLifetimes {
    fn visit_angle_bracketed_generic_arguments_mut(
        &mut self,
        args: &mut syn::AngleBracketedGenericArguments,
    ) {
        args.args = args
            .args
            .clone()
            .into_iter()
            .filter(|a| !matches!(a, GenericArgument::Lifetime(_)))
            .collect();
        visit_mut::visit_angle_bracketed_generic_arguments_mut(self, args);
    }

    fn visit_path_segment_mut(&mut self, seg: &mut syn::PathSegment) {
        visit_mut::visit_path_segment_mut(self, seg);
        if matches!(&seg.arguments, PathArguments::AngleBracketed(a) if a.args.is_empty()) {
            seg.arguments = PathArguments::None;
        }
    }
}

/// Тип текстом как `quote!` без пробелов и без параметров-времён жизни (`&'static` остаётся).
pub fn norm_ty(ty: &Type) -> String {
    let mut ty = ty.clone();
    DropLifetimes.visit_type_mut(&mut ty);
    ty.to_token_stream()
        .to_string()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

pub fn norm_text(text: &str) -> String {
    match syn::parse_str::<Type>(text) {
        Ok(ty) => norm_ty(&ty),
        Err(_) => text.chars().filter(|c| !c.is_whitespace()).collect(),
    }
}

fn phantom(ty: &Type) -> bool {
    last_ident(ty).is_some_and(|n| n == "PhantomData")
}

fn code_fields(fields: &SynFields) -> Fields {
    match fields {
        SynFields::Unit => Fields::Unit,
        SynFields::Unnamed(u) => Fields::Tuple(
            u.unnamed
                .iter()
                .filter(|f| !phantom(&f.ty))
                .map(|f| norm_ty(&f.ty))
                .collect(),
        ),
        SynFields::Named(n) => Fields::Named(
            n.named
                .iter()
                .filter(|f| !phantom(&f.ty))
                .map(|f| {
                    (
                        f.ident.as_ref().map(|i| i.to_string()).unwrap_or_default(),
                        norm_ty(&f.ty),
                    )
                })
                .collect(),
        ),
    }
}

fn frozen_fields(fields: &Fields) -> Fields {
    match fields {
        Fields::Unit => Fields::Unit,
        Fields::Tuple(t) => Fields::Tuple(t.iter().map(|x| norm_text(x)).collect()),
        Fields::Named(n) => {
            Fields::Named(n.iter().map(|(k, v)| (k.clone(), norm_text(v))).collect())
        }
    }
}

fn show(fields: &Fields) -> String {
    match fields {
        Fields::Unit => "-".into(),
        Fields::Tuple(t) => format!("({})", t.join(", ")),
        Fields::Named(n) => format!(
            "{{ {} }}",
            n.iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

pub fn check(ctx: &Ctx, found: &mut Found) {
    frozen_in_code(ctx, found);
    crate::closure::check(ctx, found);
}

/// Объявление `name` в файле `local` (не тестовое, на любом уровне вложенных модулей).
fn find_def<'a>(file: &'a File, name: &str) -> Option<&'a Item> {
    let mut out = None;
    walk(&file.ast.items, file.test, &mut |item, test| {
        let hit = match item {
            Item::Struct(s) => s.ident == name,
            Item::Enum(e) => e.ident == name,
            Item::Type(t) => t.ident == name,
            _ => false,
        };
        if hit && !test && out.is_none() {
            out = Some(item);
        }
    });
    out
}

/// К12: типы 3.11 на своих местах (`PLACES`) равны заморозке.
fn frozen_in_code(ctx: &Ctx, found: &mut Found) {
    let mut present = 0;
    let mut total = 0;
    for (name, spec) in &ctx.frozen.types {
        let Some(place) = ctx.frozen.places.get(name) else {
            continue;
        };
        if name == "Part" || name == "Answer" {
            continue;
        }
        total += 1;
        let rel = format!("crates/pepe/src/{place}");
        let Some(file) = ctx.model.by_rel(&rel) else {
            continue;
        };
        let Some(item) = find_def(file, name) else {
            continue;
        };
        present += 1;
        let mut push = |at: usize, text: String| {
            found.push(Finding::new("К12", &rel, at, format!("{name}: {text}")))
        };
        match (item, spec) {
            (Item::Enum(e), Spec::Enum(want)) => {
                for v in &e.variants {
                    let have = code_fields(&v.fields);
                    let at = line(v.ident.span());
                    match want.iter().find(|(n, _)| v.ident == n) {
                        // Лишние варианты `Effect` считает К5.
                        None if name == "Effect" => {}
                        None => push(at, format!("вариант {} сверх заморозки", v.ident)),
                        Some((_, w)) if frozen_fields(w) != have => push(
                            at,
                            format!(
                                "{} {} вместо {}",
                                v.ident,
                                show(&have),
                                show(&frozen_fields(w))
                            ),
                        ),
                        _ => {}
                    }
                }
                for (n, _) in want {
                    if !e.variants.iter().any(|v| v.ident == n) {
                        push(line(e.ident.span()), format!("нет варианта {n}"));
                    }
                }
            }
            (Item::Struct(s), Spec::Struct(want)) => {
                let have = code_fields(&s.fields);
                let want = frozen_fields(&Fields::Named(want.clone()));
                if have != want {
                    push(
                        line(s.ident.span()),
                        format!("поля {} вместо {}", show(&have), show(&want)),
                    );
                }
            }
            (Item::Type(t), Spec::Alias(want)) => {
                if norm_ty(&t.ty) != norm_text(want) {
                    push(
                        line(t.ident.span()),
                        format!("{} вместо {want}", norm_ty(&t.ty)),
                    );
                }
            }
            (item, _) => push(
                line(item.span()),
                "вид объявления не как в заморозке".into(),
            ),
        }
    }
    measure(ctx, found, &mut present, &mut total);
    parts_list(ctx, found);
    answers(ctx, found);
    found.count("К12", present, true);
    found.row(
        "К12",
        format!("в коде {present} из {total} типов 3.11"),
        "= списки",
    );
}

fn measure(ctx: &Ctx, found: &mut Found, present: &mut usize, total: &mut usize) {
    let Some(place) = ctx.frozen.places.get("Measure") else {
        return;
    };
    *total += 1;
    let rel = format!("crates/pepe/src/{place}");
    let Some(file) = ctx.model.by_rel(&rel) else {
        return;
    };
    let mut have = Vec::new();
    walk(&file.ast.items, file.test, &mut |item, test| {
        let Item::Impl(i) = item else {
            return;
        };
        if test || i.trait_.is_some() || last_ident(&i.self_ty).is_none_or(|n| n != "Measure") {
            return;
        }
        for it in &i.items {
            if let ImplItem::Fn(f) = it
                && !matches!(f.vis, syn::Visibility::Inherited)
                && !is_test(&f.attrs)
            {
                let params: Vec<String> = f
                    .sig
                    .inputs
                    .iter()
                    .filter_map(|a| match a {
                        syn::FnArg::Typed(t) => {
                            Some(format!("{}:{}", t.pat.to_token_stream(), norm_ty(&t.ty)))
                        }
                        syn::FnArg::Receiver(_) => None,
                    })
                    .map(|p| p.replace(' ', ""))
                    .collect();
                let ret = match &f.sig.output {
                    syn::ReturnType::Default => String::new(),
                    syn::ReturnType::Type(_, t) => norm_ty(t),
                };
                have.push((f.sig.ident.to_string(), params, ret, line(f.sig.span())));
            }
        }
    });
    if have.is_empty() {
        return;
    }
    *present += 1;
    for (name, params, ret) in &ctx.frozen.measure {
        let want_params: Vec<String> = params
            .iter()
            .map(|p| {
                let (n, t) = p.split_once(':').unwrap_or((p, ""));
                format!("{}:{}", n.trim(), norm_text(t))
            })
            .collect();
        let want_ret = norm_text(ret);
        match have.iter().find(|(n, ..)| n == name) {
            None => found.push(Finding::new(
                "К12",
                &rel,
                1,
                format!("Measure: нет метода {name}"),
            )),
            Some((_, p, r, at)) if *p != want_params || *r != want_ret => {
                let text = format!(
                    "Measure::{name}({}) -> {r} вместо ({}) -> {want_ret}",
                    p.join(", "),
                    want_params.join(", ")
                );
                found.push(Finding::new("К12", &rel, *at, text));
            }
            _ => {}
        }
    }
    for (name, _, _, at) in &have {
        if !ctx.frozen.measure.iter().any(|(n, ..)| n == name) {
            found.push(Finding::new(
                "К12",
                &rel,
                *at,
                format!("Measure: метод {name} сверх заморозки"),
            ));
        }
    }
}

/// Типы полей `components!(..)` по порядку.
pub fn parts_entries(file: &File) -> Option<(usize, Vec<(String, bool)>)> {
    for item in &file.ast.items {
        let Item::Macro(m) = item else {
            continue;
        };
        if m.ident.is_some() || !m.mac.path.is_ident("components") {
            continue;
        }
        // Запись под `#[cfg(test)]` - подложенный компонент обвязки, не из списка.
        let (mut out, mut open, mut last, mut test) = (Vec::new(), false, None, false);
        for token in m.mac.tokens.clone() {
            match token {
                TokenTree::Group(g) if g.stream().to_string().replace(' ', "") == "cfg(test)" => {
                    test = true;
                }
                TokenTree::Ident(i) if i == "pub" => open = true,
                TokenTree::Ident(i) => last = Some(i.to_string()),
                TokenTree::Punct(p) if p.as_char() == ',' => {
                    out.extend(last.take().filter(|_| !test).map(|n| (n, open)));
                    (open, test) = (false, false);
                }
                _ => {}
            }
        }
        out.extend(last.filter(|_| !test).map(|n| (n, open)));
        return Some((line(m.span()), out));
    }
    None
}

/// К12: список `components!(..)` - ровно `Part` 3.11 по порядку.
fn parts_list(ctx: &Ctx, found: &mut Found) {
    let Some(file) = ctx.model.by_rel("crates/pepe/src/app/parts.rs") else {
        return;
    };
    let Some((at, entries)) = parts_entries(file) else {
        return;
    };
    let have: Vec<String> = entries.into_iter().map(|(n, _)| n).collect();
    let want: Vec<String> = ctx
        .frozen
        .variants("Part")
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    if have != want {
        let text = format!(
            "components!({}) не равен Part 3.11 ({})",
            have.join(", "),
            want.join(", ")
        );
        found.push(Finding::new("К12", &file.rel, at, text));
    }
}

/// К12: `type Answer` отвечающих - как `Answer` 3.11, у остальных `Never`.
fn answers(ctx: &Ctx, found: &mut Found) {
    let responders = ctx.frozen.responders();
    for (_, file) in ctx.model.pepe() {
        walk(&file.ast.items, file.test, &mut |item, test| {
            let Item::Impl(i) = item else {
                return;
            };
            let component = i
                .trait_
                .as_ref()
                .is_some_and(|(p, _)| p.segments.last().is_some_and(|s| s.ident == "Component"));
            if test || !component {
                return;
            }
            let name = last_ident(&i.self_ty).unwrap_or_default();
            for it in &i.items {
                if let ImplItem::Type(t) = it
                    && t.ident == "Answer"
                {
                    let have = norm_ty(&t.ty);
                    let want = responders
                        .iter()
                        .find(|(p, _)| *p == name)
                        .map_or("Never".to_string(), |(_, t)| norm_text(t));
                    if have != want {
                        let text = format!("{name}: type Answer = {have} вместо {want}");
                        found.push(Finding::new("К12", &file.rel, line(t.ident.span()), text));
                    }
                }
            }
        });
    }
}
