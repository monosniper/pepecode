//! К7 (компоненты, нейтральные, непомеченные модули, ячейки) и К15 (приватные поля `Parts`,
//! обращения тестов к полям `App`).

use std::collections::{BTreeMap, BTreeSet};

use syn::Item;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

use crate::access::absolute;
use crate::model::{File, Krate, last_ident, line, use_paths, walk};
use crate::{Ctx, Finding, Found, Owner, under};

const CELLS: &[&str] = &["Cell", "RefCell", "Mutex", "OnceCell", "OnceLock"];
const FORBIDDEN_STATIC: &[&str] = &[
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

struct TypeNames(BTreeSet<(String, usize)>);

impl<'ast> Visit<'ast> for TypeNames {
    fn visit_path_segment(&mut self, s: &'ast syn::PathSegment) {
        self.0.insert((s.ident.to_string(), line(s.ident.span())));
        visit::visit_path_segment(self, s);
    }
}

pub fn check(ctx: &Ctx, found: &mut Found) {
    marks(ctx, found);
    tests(ctx, found);
}

/// К7: компоненты (`impl Component for`), строки модулей, непомеченные модули, нейтральные, ячейки.
fn marks(ctx: &Ctx, found: &mut Found) {
    let components = ctx.frozen.components();
    let mut listed = BTreeSet::new();
    let mut lines: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut cells_used = BTreeSet::new();
    let mut statics_used = BTreeSet::new();
    for (_, file) in ctx.model.code() {
        let mut v = Statics(Vec::new());
        walk(&file.ast.items, file.test, &mut |item, test| {
            if !test && !matches!(item, Item::Mod(_)) {
                v.visit_item(item);
            }
        });
        for (name, at) in v.0 {
            let key = format!("{}::{name}", file.local);
            if ctx.frozen.statics.contains(&key) {
                statics_used.insert(key);
            } else {
                let text = format!("static {key} с внутренней изменяемостью вне STATICS");
                found.push(Finding::new("К7", &file.rel, at, text));
            }
        }
    }
    for (_, file) in ctx.model.code() {
        let owner = ctx.owner(file);
        let key = match &owner {
            Owner::Component(_, path) => Some(path.clone()),
            Owner::Neutral(entry) => Some(entry.clone()),
            _ => None,
        };
        if let Some(key) = key {
            let slot = lines.entry(key).or_insert((0, file.rel.clone()));
            slot.0 += ctx.model.code_lines(file);
        }
        if owner == Owner::None && !file.test && !declarations(file) {
            found.push(Finding::new(
                "К7",
                &file.rel,
                1,
                "непомеченный модуль: не компонент и не нейтральный",
            ));
        }
        let neutral = matches!(owner, Owner::Neutral(_));
        let checked = neutral || matches!(owner, Owner::Component(..));
        walk(&file.ast.items, file.test, &mut |item, test| {
            if test {
                return;
            }
            match item {
                Item::Impl(i) => {
                    let component = i.trait_.as_ref().is_some_and(|(p, _)| {
                        p.segments.last().is_some_and(|s| s.ident == "Component")
                    });
                    if !component {
                        return;
                    }
                    let name = last_ident(&i.self_ty).unwrap_or_default();
                    let at = line(i.self_ty.span());
                    if !components.contains(&name) {
                        found.push(Finding::new(
                            "К7",
                            &file.rel,
                            at,
                            format!("impl Component for {name}: не в списке 3.11"),
                        ));
                    } else {
                        listed.insert(name.clone());
                    }
                    if !matches!(&owner, Owner::Component(part, _) if *part == name) {
                        let text = format!(
                            "impl Component for {name} вне модуля {name} (MODULES): pepe-arch его не видит"
                        );
                        found.push(Finding::new("К7", &file.rel, at, text));
                    }
                    if neutral {
                        found.push(Finding::new(
                            "К7",
                            &file.rel,
                            at,
                            format!("impl Component for {name} в нейтральном"),
                        ));
                    }
                }
                Item::Static(s) if neutral => {
                    let mut names = TypeNames(BTreeSet::new());
                    names.visit_type(&s.ty);
                    if let Some((n, at)) = names
                        .0
                        .iter()
                        .find(|(n, _)| FORBIDDEN_STATIC.contains(&n.as_str()))
                    {
                        found.push(Finding::new(
                            "К7",
                            &file.rel,
                            *at,
                            format!("static с {n} в нейтральном"),
                        ));
                    }
                }
                Item::Macro(m)
                    if neutral
                        && m.mac
                            .path
                            .segments
                            .last()
                            .is_some_and(|s| s.ident == "thread_local") =>
                {
                    found.push(Finding::new(
                        "К7",
                        &file.rel,
                        line(m.span()),
                        "thread_local! в нейтральном",
                    ));
                }
                Item::Use(u) if neutral => {
                    for p in use_paths(&u.tree) {
                        if let Some(text) = neutral_import(ctx, file, &p) {
                            found.push(Finding::new("К7", &file.rel, line(u.span()), text));
                        }
                    }
                }
                _ => {}
            }
            if checked && !matches!(item, Item::Mod(_)) {
                let mut names = TypeNames(BTreeSet::new());
                names.visit_item(item);
                for (n, at) in names.0 {
                    if !CELLS.contains(&n.as_str()) {
                        continue;
                    }
                    if ctx.frozen.cells.iter().any(|c| under(&file.local, c)) {
                        cells_used.insert(file.local.clone());
                    } else {
                        found.push(Finding::new(
                            "К7",
                            &file.rel,
                            at,
                            format!("{n} вне списка CELLS"),
                        ));
                    }
                }
            }
        });
    }
    let limit = ctx.frozen.limit("К7");
    let mut biggest = (0, String::new());
    for (key, (n, rel)) in &lines {
        if *n > biggest.0 {
            biggest = (*n, key.clone());
        }
        if *n > limit {
            found.push(
                Finding::new("К7", rel, 1, format!("строк модуля `{key}` {n} > {limit}"))
                    .keyed(key.clone()),
            );
        }
    }
    for key in &ctx.frozen.statics {
        if !statics_used.contains(key) {
            let text = format!("STATICS: `{key}` нет - убери из списка (сократи)");
            found.push(Finding::new("К18", "tools/arch/src/frozen.rs", 0, text));
        }
    }
    for cell in &ctx.frozen.cells {
        if !cells_used.iter().any(|f| under(f, cell)) {
            let text = format!("CELLS: `{cell}` без Cell/Mutex - убери из списка (сократи)");
            found.push(Finding::new("К18", "tools/arch/src/frozen.rs", 0, text));
        }
    }
    found.count("К7", listed.len(), true);
    found.row(
        "К7",
        format!("{} из {}", listed.len(), components.len()),
        format!("= {}", components.len()),
    );
    found.row(
        "К7",
        format!("наибольший модуль `{}` {}", biggest.1, biggest.0),
        format!("≤ {limit}"),
    );
}

/// `static` с внутренней изменяемостью на любой глубине (в теле функции, в `thread_local!`).
struct Statics(Vec<(String, usize)>);

impl<'ast> Visit<'ast> for Statics {
    fn visit_item(&mut self, item: &'ast Item) {
        if crate::model::is_test(crate::model::attrs(item)) {
            return;
        }
        visit::visit_item(self, item);
    }

    fn visit_item_static(&mut self, s: &'ast syn::ItemStatic) {
        if mutable(&s.ty) {
            self.0.push((s.ident.to_string(), line(s.ident.span())));
        }
        visit::visit_item_static(self, s);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        if m.path
            .segments
            .last()
            .is_some_and(|s| s.ident == "thread_local")
            && let Ok(file) = syn::parse2::<syn::File>(m.tokens.clone())
        {
            for item in &file.items {
                self.visit_item(item);
            }
        }
        visit::visit_macro(self, m);
    }
}

/// Тип `static` с внутренней изменяемостью: ячейки, замки, `Atomic*`, `LazyLock`.
fn mutable(ty: &syn::Type) -> bool {
    let mut names = TypeNames(BTreeSet::new());
    names.visit_type(ty);
    names.0.iter().any(|(n, _)| {
        FORBIDDEN_STATIC.contains(&n.as_str()) || n.starts_with("Atomic") || n == "LazyLock"
    })
}

/// Импорт нейтрального модуля: только нейтральные и `msg` компонентов.
fn neutral_import(ctx: &Ctx, file: &File, path: &[String]) -> Option<String> {
    // Компонентов в `pepe-lib` нет: чужое он не импортирует по границе крейтов.
    if file.krate == Krate::Lib {
        return None;
    }
    let abs = absolute(file, path)?;
    let local = abs.join("/");
    let shown = path.join("::");
    for len in (1..=abs.len()).rev() {
        let prefix = abs[..len].join("/");
        let rs = format!("{prefix}.rs");
        if !ctx.model.files.iter().any(|f| {
            f.krate == Krate::Pepe && (f.local == rs || f.local == format!("{prefix}/mod.rs"))
        }) {
            continue;
        }
        return match ctx.owner_local(&rs) {
            Owner::Neutral(_) => None,
            Owner::Component(_, comp) if local.starts_with(&format!("{comp}/msg")) => None,
            Owner::Component(part, _) => {
                Some(format!("нейтральный импортирует {part} мимо msg: {shown}"))
            }
            _ => Some(format!("нейтральный импортирует не нейтральное: {shown}")),
        };
    }
    None
}

/// К15: приватные поля `Parts` (`components!` в `app/parts.rs`, поле без `pub`) против списка
/// `PRIVATE`; обращения `app.<поле>` в тестах - по полю.
fn tests(ctx: &Ctx, found: &mut Found) {
    let mut private = Vec::new();
    if let Some(file) = ctx.model.by_rel("crates/pepe/src/app/parts.rs") {
        for item in &file.ast.items {
            if let Item::Macro(m) = item
                && m.ident.is_none()
                && m.mac.path.is_ident("components")
            {
                private = crate::types::parts_entries(file)
                    .map(|(_, e)| {
                        e.into_iter()
                            .filter(|(_, open)| !open)
                            .map(|(n, _)| n)
                            .collect()
                    })
                    .unwrap_or_default();
                for name in &private {
                    if !ctx.frozen.private.contains(name) {
                        found.push(Finding::new(
                            "К15",
                            &file.rel,
                            line(m.span()),
                            format!("{name} приватен, а в PRIVATE его нет"),
                        ));
                    }
                }
                for name in &ctx.frozen.private {
                    if !private.contains(name) {
                        found.push(Finding::new(
                            "К15",
                            &file.rel,
                            line(m.span()),
                            format!("{name} в PRIVATE, а поле с pub"),
                        ));
                    }
                }
            }
        }
    }
    let mut total = 0;
    for (_, file) in ctx.model.pepe() {
        let mut v = AppFields { fields: Vec::new() };
        walk(&file.ast.items, file.test, &mut |item, test| {
            if test && !matches!(item, Item::Mod(_)) {
                v.visit_item(item);
            }
        });
        for (name, at) in v.fields {
            if ctx.frozen.app_fields.contains(&name) {
                continue;
            }
            total += 1;
            found.push(
                Finding::new(
                    "К15",
                    &file.rel,
                    at,
                    format!("тест обращается к app.{name}"),
                )
                .keyed(format!("app.{name}")),
            );
        }
    }
    found.count("К15", private.len(), true);
    let all = ctx.frozen.components().len();
    found.row(
        "К15",
        format!(
            "приватных {} из {all}, обращений тестов {total}",
            private.len()
        ),
        "все; 0",
    );
}

struct AppFields {
    fields: Vec<(String, usize)>,
}

impl<'ast> Visit<'ast> for AppFields {
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        for e in crate::model::macro_exprs(m) {
            Visit::visit_expr(self, &e);
        }
    }

    fn visit_expr_field(&mut self, e: &'ast syn::ExprField) {
        // `app.parts.<поле>` - то же обращение к компоненту, что `app.<поле>`.
        let base_app = app(&e.base)
            || matches!(&*e.base, syn::Expr::Field(f)
                if matches!(&f.member, syn::Member::Named(n) if n == "parts") && app(&f.base));
        if base_app && let syn::Member::Named(name) = &e.member {
            self.fields.push((name.to_string(), line(name.span())));
        }
        visit::visit_expr_field(self, e);
    }
}

/// `app` или `self.app`.
fn app(e: &syn::Expr) -> bool {
    match e {
        syn::Expr::Path(p) => p.path.is_ident("app"),
        syn::Expr::Field(f) => {
            matches!(&f.member, syn::Member::Named(n) if n == "app")
                && matches!(&*f.base, syn::Expr::Path(p) if p.path.is_ident("self"))
        }
        _ => false,
    }
}

/// Файл только объявляет подмодули (`mod x;`, `pub(crate) mod y;`): своего кода у него нет.
fn declarations(file: &File) -> bool {
    file.ast
        .items
        .iter()
        .all(|i| matches!(i, Item::Mod(m) if m.content.is_none()))
}
