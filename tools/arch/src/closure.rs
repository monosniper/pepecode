//! К13: замыкание типов сообщений, ответов и фактов.

use std::collections::{BTreeSet, HashSet};

use syn::spanned::Spanned;
use syn::{GenericArgument, ImplItem, Item, PathArguments, Type};

use crate::model::{DefItem, File, Krate, Res, last_ident, line, segs, walk};
use crate::{Ctx, Finding, Found, Owner};

fn bad(found: &mut Found, rel: &str, at: usize, text: String) {
    found.push(Finding::new("К13", rel, at, text));
}

const FORBIDDEN: &[&str] = &[
    "Fn",
    "FnMut",
    "FnOnce",
    "Rc",
    "Weak",
    "Cell",
    "RefCell",
    "OnceCell",
    "OnceLock",
    "Mutex",
    "RwLock",
    "Sender",
    "SyncSender",
    "Receiver",
];

struct Walker<'a> {
    ctx: &'a Ctx<'a>,
    seen: HashSet<(Krate, String, String)>,
    closure: BTreeSet<(Krate, String, String)>,
}

/// Где встретился тип: файл, модуль, крейт, параметры-типы объявления.
#[derive(Clone)]
struct Site<'a> {
    rel: &'a str,
    module: &'a str,
    krate: Krate,
    generics: Vec<String>,
    /// Объявление непрозрачное: проверяется только на запрещённое.
    opaque: bool,
    /// Поле варианта `<A>Msg`: допустим `Asker<A>`.
    asker: Option<String>,
}

impl Walker<'_> {
    fn ty(&mut self, ty: &Type, site: &Site, found: &mut Found) {
        let at = line(ty.span());
        match ty {
            Type::Reference(r) => {
                if r.lifetime.as_ref().is_none_or(|l| l.ident != "static") {
                    bad(found, site.rel, at, "ссылка не 'static".into());
                }
                self.ty(&r.elem, site, found);
            }
            Type::Ptr(_) => bad(found, site.rel, at, "сырой указатель".into()),
            Type::TraitObject(_) => bad(found, site.rel, at, "dyn".into()),
            Type::ImplTrait(_) => bad(found, site.rel, at, "impl".into()),
            Type::FnPtr(_) => bad(found, site.rel, at, "fn(".into()),
            Type::Tuple(t) => t.elems.iter().for_each(|e| self.ty(e, site, found)),
            Type::Array(a) => self.ty(&a.elem, site, found),
            Type::Slice(s) => self.ty(&s.elem, site, found),
            Type::Paren(p) => self.ty(&p.elem, site, found),
            Type::Group(g) => self.ty(&g.elem, site, found),
            Type::Path(p) => self.path(&p.path, site, at, found),
            _ => {}
        }
    }

    fn path(&mut self, path: &syn::Path, site: &Site, at: usize, found: &mut Found) {
        let Some(last) = path.segments.last() else {
            return;
        };
        let name = last.ident.to_string();
        if FORBIDDEN.contains(&name.as_str()) || name.starts_with("Atomic") {
            bad(found, site.rel, at, format!("запрещённый {name}"));
            return;
        }
        let args: Vec<&Type> = match &last.arguments {
            PathArguments::AngleBracketed(a) => a
                .args
                .iter()
                .filter_map(|g| match g {
                    GenericArgument::Type(t) => Some(t),
                    _ => None,
                })
                .collect(),
            PathArguments::Parenthesized(_) => {
                bad(found, site.rel, at, format!("{name}(..)"));
                return;
            }
            PathArguments::None => Vec::new(),
        };
        if name == "Asker" {
            let of = args.first().and_then(|t| last_ident(t)).unwrap_or_default();
            if site.asker.as_deref() != Some(of.as_str()) {
                bad(
                    found,
                    site.rel,
                    at,
                    format!("Asker<{of}> вне поля варианта {of}Msg"),
                );
            }
            return;
        }
        // `Option<Asker<A>>` в поле варианта `<A>Msg` - то же поле права ответа.
        let asker = (name == "Option").then(|| site.asker.clone()).flatten();
        for arg in &args {
            self.ty(
                arg,
                &Site {
                    asker: asker.clone(),
                    ..site.clone()
                },
                found,
            );
        }
        if path.segments.len() == 1 && site.generics.contains(&name) {
            return;
        }
        let res = self.ctx.model.resolve(site.krate, site.module, &segs(path));
        let opaque = self.ctx.frozen.opaque.contains_key(&name);
        match &res {
            Res::Std(_) => {}
            Res::Extern(krate, _) => {
                if !opaque && !site.opaque {
                    bad(
                        found,
                        site.rel,
                        at,
                        format!("{krate}::{name} - внешний тип не из непрозрачных 3.11"),
                    );
                }
            }
            Res::Unknown => {
                // `Part`, `Answer` генерирует `components!`: в разборе их нет.
                let generated = self
                    .ctx
                    .frozen
                    .places
                    .get(&name)
                    .is_some_and(|p| p == "app/parts.rs");
                if !opaque && !site.opaque && !generated {
                    bad(
                        found,
                        site.rel,
                        at,
                        format!("не разрешить путь {}", segs(path).join("::")),
                    );
                }
            }
            Res::Local(krate, module, n) => {
                let key = (*krate, module.clone(), n.clone());
                let Some(def) = self.ctx.model.def(&res) else {
                    return;
                };
                let file = &self.ctx.model.files[def.file];
                if !site.opaque && !opaque {
                    if n == "Effect" && file.local.starts_with("app/") {
                        bad(
                            found,
                            site.rel,
                            at,
                            "Effect достижим из сообщений и фактов".into(),
                        );
                    }
                    if !self.allowed(file, n) {
                        bad(
                            found,
                            site.rel,
                            at,
                            format!(
                                "{n} из {} - не msg.rs, app/ask.rs, app/effect.rs, нейтральный",
                                file.rel
                            ),
                        );
                    }
                }
                self.closure.insert(key.clone());
                if self.seen.insert(key) {
                    let inner = Site {
                        rel: &file.rel,
                        module,
                        krate: *krate,
                        generics: Vec::new(),
                        opaque: site.opaque || opaque,
                        asker: None,
                    };
                    self.def(&def.item.clone(), &inner, found);
                }
            }
        }
    }

    /// Тип `name` из файла `file` допустим в замыкании: не крейт `pepe`, `msg.rs`, `app/ask.rs`,
    /// `app/effect.rs`, нейтральный или тип заморозки (```types, `код bebc3d6`) на своём месте
    /// (`Place` - `app/measure.rs`, И109).
    fn allowed(&self, file: &File, name: &str) -> bool {
        if file.krate != Krate::Pepe {
            return true;
        }
        let local = file.local.as_str();
        let frozen = &self.ctx.frozen;
        let coded = (frozen.code.contains(name) || frozen.types.contains_key(name))
            && frozen.places.get(name).is_some_and(|p| p == local);
        coded
            || local.ends_with("/msg.rs")
            || local == "msg.rs"
            || local == "app/ask.rs"
            || local == "app/effect.rs"
            || matches!(self.ctx.owner(file), Owner::Neutral(_))
    }

    fn def(&mut self, item: &DefItem, site: &Site, found: &mut Found) {
        let generics = |g: &syn::Generics| {
            g.type_params()
                .map(|p| p.ident.to_string())
                .collect::<Vec<_>>()
        };
        match item {
            DefItem::Struct(s) => {
                let site = Site {
                    generics: generics(&s.generics),
                    ..site.clone()
                };
                for f in &s.fields {
                    self.ty(&f.ty, &site, found);
                }
            }
            DefItem::Enum(e) => {
                let site = Site {
                    generics: generics(&e.generics),
                    ..site.clone()
                };
                for v in &e.variants {
                    for f in &v.fields {
                        self.ty(&f.ty, &site, found);
                    }
                }
            }
            DefItem::Alias(t) => {
                let site = Site {
                    generics: generics(&t.generics),
                    ..site.clone()
                };
                self.ty(&t.ty, &site, found);
            }
            DefItem::Other => {}
        }
    }
}

/// К13: от входа компонентов (`enum <X>Msg` в `*/msg.rs`, `type Msg`), `type Answer` компонентов и
/// `Fact` - замыкание типов.
pub fn check(ctx: &Ctx, found: &mut Found) {
    let mut w = Walker {
        ctx,
        seen: HashSet::new(),
        closure: BTreeSet::new(),
    };
    let before = found.findings.len();
    let mut roots = 0;
    // Вход компонента: `enum <X>Msg` в `*/msg.rs` и `type Msg` у `impl Component`, где бы ни лежал.
    for (owner, index, e) in crate::leaves::msg_roots(ctx) {
        let file = &ctx.model.files[index];
        roots += 1;
        let key = (Krate::Pepe, file.module.clone(), e.ident.to_string());
        w.closure.insert(key.clone());
        w.seen.insert(key);
        let site = Site {
            rel: &file.rel,
            module: &file.module,
            krate: Krate::Pepe,
            generics: Vec::new(),
            opaque: false,
            asker: Some(owner.clone()),
        };
        for v in &e.variants {
            for f in &v.fields {
                w.ty(&f.ty, &site, found);
            }
        }
    }
    for (_, file) in ctx.model.pepe() {
        walk(&file.ast.items, file.test, &mut |item, test| {
            if test {
                return;
            }
            let site = Site {
                rel: &file.rel,
                module: &file.module,
                krate: Krate::Pepe,
                generics: Vec::new(),
                opaque: false,
                asker: None,
            };
            match item {
                Item::Enum(e)
                    if e.ident == "Fact"
                        && ctx
                            .frozen
                            .places
                            .get("Fact")
                            .is_some_and(|p| file.local == *p) =>
                {
                    roots += 1;
                    w.closure
                        .insert((Krate::Pepe, file.module.clone(), "Fact".into()));
                    w.seen
                        .insert((Krate::Pepe, file.module.clone(), "Fact".into()));
                    w.def(&DefItem::Enum(e.clone()), &site, found);
                }
                Item::Impl(i)
                    if i.trait_.as_ref().is_some_and(|(p, _)| {
                        p.segments.last().is_some_and(|s| s.ident == "Component")
                    }) =>
                {
                    for it in &i.items {
                        if let ImplItem::Type(t) = it
                            && t.ident == "Answer"
                        {
                            roots += 1;
                            w.ty(&t.ty, &site, found);
                        }
                    }
                }
                _ => {}
            }
        });
    }
    // Типы ответов 3.11 на своих местах - корни, даже пока `type Answer` у компонента нет.
    for (_, tname) in ctx.frozen.responders() {
        let Some(place) = ctx.frozen.places.get(&tname) else {
            continue;
        };
        let Some(file) = ctx.model.by_rel(&format!("crates/pepe/src/{place}")) else {
            continue;
        };
        let key = (Krate::Pepe, file.module.clone(), tname.clone());
        if let Some(def) = ctx.model.defs.get(&key)
            && w.seen.insert(key.clone())
        {
            roots += 1;
            w.closure.insert(key);
            let site = Site {
                rel: &file.rel,
                module: &file.module,
                krate: Krate::Pepe,
                generics: Vec::new(),
                opaque: false,
                asker: None,
            };
            w.def(&def.item.clone(), &site, found);
        }
    }
    debug_impls(ctx, &w.closure, found);
    let errors = found.findings.len() - before;
    found.row(
        "К13",
        format!(
            "корней {roots}, типов в замыкании {}, нарушений {errors}",
            w.closure.len()
        ),
        0,
    );
}

/// Ручной `impl Debug for` типа из замыкания.
fn debug_impls(ctx: &Ctx, closure: &BTreeSet<(Krate, String, String)>, found: &mut Found) {
    for file in &ctx.model.files {
        walk(&file.ast.items, file.test, &mut |item, _| {
            let Item::Impl(i) = item else {
                return;
            };
            let debug = i
                .trait_
                .as_ref()
                .is_some_and(|(p, _)| p.segments.last().is_some_and(|s| s.ident == "Debug"));
            if !debug {
                return;
            }
            let Type::Path(p) = &*i.self_ty else {
                return;
            };
            // Непрозрачный тип - не канал: его сводка `Debug` - дело его крейта.
            if let Res::Local(k, m, n) = ctx.model.resolve(file.krate, &file.module, &segs(&p.path))
                && closure.contains(&(k, m, n.clone()))
                && !ctx.frozen.opaque.contains_key(&n)
            {
                found.push(Finding::new(
                    "К13",
                    &file.rel,
                    line(i.self_ty.span()),
                    format!("ручной impl Debug for {n}"),
                ));
            }
        });
    }
}
