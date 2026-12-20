//! Модель кода: файлы крейтов, дерево модулей, объявления, `use` и разрешение путей.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use proc_macro2::Span;
use syn::spanned::Spanned;
use syn::{Attribute, Item, UseTree};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Krate {
    Pepe,
    Lib,
    Core,
    Ui,
}

impl Krate {
    pub const ALL: [Krate; 4] = [Krate::Pepe, Krate::Lib, Krate::Core, Krate::Ui];

    pub fn name(self) -> &'static str {
        match self {
            Krate::Pepe => "pepe",
            Krate::Lib => "pepe_lib",
            Krate::Core => "pepe_core",
            Krate::Ui => "pepe_ui",
        }
    }

    pub fn dir(self) -> &'static str {
        match self {
            Krate::Pepe => "crates/pepe/src",
            Krate::Lib => "crates/lib/src",
            Krate::Core => "crates/core/src",
            Krate::Ui => "crates/ui/src",
        }
    }
}

pub struct File {
    /// Путь от корня репозитория.
    pub rel: String,
    /// Путь от каталога `src` крейта.
    pub local: String,
    pub krate: Krate,
    /// Модуль файла: `editor/tabs` (`mod.rs` - каталог, `main.rs`/`lib.rs` - пусто).
    pub module: String,
    pub text: String,
    pub ast: syn::File,
    /// Файл - модуль `#[cfg(test)] mod x;` или внутри такого.
    pub test: bool,
}

/// Объявление типа.
#[derive(Clone)]
pub enum DefItem {
    Struct(syn::ItemStruct),
    Enum(syn::ItemEnum),
    Alias(syn::ItemType),
    Other,
}

#[derive(Clone)]
pub struct Def {
    pub file: usize,
    pub item: DefItem,
    pub test: bool,
}

#[derive(Default)]
pub struct Uses {
    pub names: HashMap<String, Vec<String>>,
    pub globs: Vec<Vec<String>>,
}

/// Чем оказался путь.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Res {
    /// Объявление в одном из крейтов: крейт, модуль, имя.
    Local(Krate, String, String),
    /// `std`, `core`, `alloc`, прелюдия, примитив.
    Std(String),
    /// Внешний крейт и имя.
    Extern(String, String),
    Unknown,
}

pub struct Model {
    pub files: Vec<File>,
    pub defs: HashMap<(Krate, String, String), Def>,
    pub uses: HashMap<(Krate, String), Uses>,
    pub modules: BTreeSet<(Krate, String)>,
}

const PRELUDE: &[&str] = &[
    "Option",
    "Some",
    "None",
    "Result",
    "Ok",
    "Err",
    "Vec",
    "String",
    "Box",
    "ToString",
    "ToOwned",
    "Clone",
    "Copy",
    "Send",
    "Sync",
    "Sized",
    "Default",
    "Debug",
    "PartialEq",
    "Eq",
    "Iterator",
    "IntoIterator",
    "From",
    "Into",
    "Fn",
    "FnMut",
    "FnOnce",
    "Drop",
    "Self",
    "bool",
    "char",
    "str",
    "u8",
    "u16",
    "u32",
    "u64",
    "u128",
    "usize",
    "i8",
    "i16",
    "i32",
    "i64",
    "i128",
    "isize",
    "f32",
    "f64",
];

pub fn line(span: Span) -> usize {
    span.start().line
}

/// Код только для тестов: `#[test]`, `cfg(test)`, `cfg(feature = "tests")` у `pepe-lib`; и
/// инструмента замеров `cfg(feature = "measure")`: в редактор он не собирается. `any` - все
/// условия такие, `all` - хоть одно.
pub fn is_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        let path = a.path();
        if path.is_ident("test") {
            return true;
        }
        path.is_ident("cfg") && a.parse_args::<syn::Meta>().is_ok_and(|meta| testish(&meta))
    })
}

/// Условие `cfg`, при котором код собирается только в тесты или в замеры.
fn testish(meta: &syn::Meta) -> bool {
    match meta {
        syn::Meta::Path(path) => path.is_ident("test"),
        syn::Meta::NameValue(m) => {
            m.path.is_ident("feature")
                && matches!(&m.value, syn::Expr::Lit(l) if matches!(&l.lit, syn::Lit::Str(s) if ["tests", "measure"].contains(&s.value().as_str())))
        }
        syn::Meta::List(list) => {
            let parse = syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated;
            let Ok(inner) = list.parse_args_with(parse) else {
                return false;
            };
            match list.path.get_ident().map(|it| it.to_string()).as_deref() {
                Some("any") => inner.iter().all(testish),
                Some("all") => inner.iter().any(testish),
                _ => false,
            }
        }
    }
}

fn module_of(local: &str) -> String {
    let stem = local.trim_end_matches(".rs");
    if stem == "main" || stem == "lib" {
        return String::new();
    }
    stem.strip_suffix("/mod").unwrap_or(stem).to_string()
}

fn join(module: &str, name: &str) -> String {
    if module.is_empty() {
        name.to_string()
    } else {
        format!("{module}/{name}")
    }
}

fn parent(module: &str) -> String {
    module
        .rsplit_once('/')
        .map(|(p, _)| p.to_string())
        .unwrap_or_default()
}

/// Файлы `.rs` каталогов `roots/<dir>`: поздний корень заменяет файл раннего с тем же путём.
pub fn sources(roots: &[PathBuf], dir: &str) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    for root in roots {
        let mut stack = vec![root.join(dir)];
        while let Some(at) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&at) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    // Список рисования - часть `crates/next`: её проверяет `next`.
                    if !path.ends_with("crates/ui/src/draw") {
                        stack.push(path);
                    }
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let rel = path.strip_prefix(root).unwrap_or(&path);
                    out.insert(rel.to_string_lossy().replace('\\', "/"), path.clone());
                }
            }
        }
    }
    out
}

impl Model {
    pub fn load(roots: &[PathBuf]) -> Result<Model, String> {
        let mut model = Model {
            files: Vec::new(),
            defs: HashMap::new(),
            uses: HashMap::new(),
            modules: BTreeSet::new(),
        };
        for krate in Krate::ALL {
            for (rel, path) in sources(roots, krate.dir()) {
                let text = std::fs::read_to_string(&path).map_err(|e| format!("{rel}: {e}"))?;
                let ast = syn::parse_file(&text)
                    .map_err(|e| format!("{rel}:{}: не разобрать: {e}", e.span().start().line))?;
                let local = rel[krate.dir().len() + 1..].to_string();
                let module = module_of(&local);
                model.files.push(File {
                    rel,
                    local,
                    krate,
                    module,
                    text,
                    ast,
                    test: false,
                });
            }
        }
        let mut tests = BTreeSet::new();
        for file in &model.files {
            collect_test_mods(&file.ast.items, file.krate, &file.module, &mut tests);
        }
        for file in &mut model.files {
            file.test = tests.iter().any(|(k, m)| {
                *k == file.krate && (file.module == *m || file.module.starts_with(&format!("{m}/")))
            });
        }
        for index in 0..model.files.len() {
            let (krate, module, test) = {
                let f = &model.files[index];
                (f.krate, f.module.clone(), f.test)
            };
            let mut up = module.clone();
            loop {
                model.modules.insert((krate, up.clone()));
                if up.is_empty() {
                    break;
                }
                up = parent(&up);
            }
            let items = model.files[index].ast.items.clone();
            model.index(index, krate, &module, &items, test);
        }
        Ok(model)
    }

    fn index(&mut self, file: usize, krate: Krate, module: &str, items: &[Item], test: bool) {
        for item in items {
            let def = |item: DefItem, attrs: &[Attribute]| Def {
                file,
                item,
                test: test || is_test(attrs),
            };
            let (name, entry) = match item {
                Item::Struct(s) => (
                    s.ident.to_string(),
                    def(DefItem::Struct(s.clone()), &s.attrs),
                ),
                Item::Enum(e) => (e.ident.to_string(), def(DefItem::Enum(e.clone()), &e.attrs)),
                Item::Type(t) => (
                    t.ident.to_string(),
                    def(DefItem::Alias(t.clone()), &t.attrs),
                ),
                Item::Trait(t) => (t.ident.to_string(), def(DefItem::Other, &t.attrs)),
                Item::Fn(f) => (f.sig.ident.to_string(), def(DefItem::Other, &f.attrs)),
                Item::Const(c) => (c.ident.to_string(), def(DefItem::Other, &c.attrs)),
                Item::Static(s) => (s.ident.to_string(), def(DefItem::Other, &s.attrs)),
                Item::Union(u) => (u.ident.to_string(), def(DefItem::Other, &u.attrs)),
                Item::Mod(m) => {
                    let inner = join(module, &m.ident.to_string());
                    self.modules.insert((krate, inner.clone()));
                    if let Some((_, items)) = &m.content {
                        self.index(file, krate, &inner, items, test || is_test(&m.attrs));
                    }
                    continue;
                }
                Item::Use(u) => {
                    let uses = self.uses.entry((krate, module.to_string())).or_default();
                    flatten(&u.tree, Vec::new(), uses);
                    continue;
                }
                Item::Macro(m) => match &m.ident {
                    Some(ident) => (ident.to_string(), def(DefItem::Other, &m.attrs)),
                    None => continue,
                },
                _ => continue,
            };
            let key = (krate, module.to_string(), name);
            // Не тестовое объявление важнее тестового с тем же именем.
            if self.defs.get(&key).is_none_or(|old| old.test) {
                self.defs.insert(key, entry);
            }
        }
    }

    /// Разрешает путь `segs` из модуля `module` крейта `krate`.
    pub fn resolve(&self, krate: Krate, module: &str, segs: &[String]) -> Res {
        self.resolve_depth(krate, module, segs, 0)
    }

    fn resolve_depth(&self, krate: Krate, module: &str, segs: &[String], depth: usize) -> Res {
        if segs.is_empty() || depth > 16 {
            return Res::Unknown;
        }
        let first = segs[0].as_str();
        let rest = &segs[1..];
        match first {
            "crate" => return self.walk(krate, String::new(), rest, depth),
            "self" => return self.walk(krate, module.to_string(), rest, depth),
            "super" => {
                let mut up = parent(module);
                let mut rest = rest;
                while rest.first().is_some_and(|s| s == "super") {
                    up = parent(&up);
                    rest = &rest[1..];
                }
                return self.walk(krate, up, rest, depth);
            }
            "std" | "core" | "alloc" => {
                return Res::Std(segs.last().cloned().unwrap_or_default());
            }
            "pepe_lib" => return self.walk(Krate::Lib, String::new(), rest, depth),
            "pepe_core" => return self.walk(Krate::Core, String::new(), rest, depth),
            "pepe_ui" => return self.walk(Krate::Ui, String::new(), rest, depth),
            _ => {}
        }
        let local = self
            .defs
            .contains_key(&(krate, module.to_string(), first.to_string()))
            || self.modules.contains(&(krate, join(module, first)));
        if local {
            return self.walk(krate, module.to_string(), segs, depth);
        }
        if let Some(uses) = self.uses.get(&(krate, module.to_string())) {
            if let Some(target) = uses.names.get(first) {
                let mut full = target.clone();
                full.extend_from_slice(rest);
                return self.resolve_depth(krate, module, &full, depth + 1);
            }
            for glob in &uses.globs {
                let mut full = glob.clone();
                full.extend_from_slice(segs);
                if let found @ Res::Local(..) = self.resolve_depth(krate, module, &full, depth + 1)
                {
                    return found;
                }
            }
        }
        if PRELUDE.contains(&first) {
            return Res::Std(segs.last().cloned().unwrap_or_default());
        }
        if rest.is_empty() {
            return Res::Unknown;
        }
        if first.chars().next().is_some_and(|c| c.is_lowercase()) {
            return Res::Extern(first.to_string(), segs.last().cloned().unwrap_or_default());
        }
        Res::Unknown
    }

    fn walk(&self, krate: Krate, mut module: String, segs: &[String], depth: usize) -> Res {
        let mut i = 0;
        while i < segs.len() {
            let name = &segs[i];
            let last = i + 1 == segs.len();
            let inner = join(&module, name);
            if !last && self.modules.contains(&(krate, inner.clone())) {
                module = inner;
                i += 1;
                continue;
            }
            if self
                .defs
                .contains_key(&(krate, module.clone(), name.clone()))
            {
                // `Тип::Вариант` и `Тип::метод` - сам тип.
                return Res::Local(krate, module, name.clone());
            }
            if let Some(uses) = self.uses.get(&(krate, module.clone())) {
                if let Some(target) = uses.names.get(name) {
                    let mut full = target.clone();
                    full.extend_from_slice(&segs[i + 1..]);
                    return self.resolve_depth(krate, &module, &full, depth + 1);
                }
                for glob in &uses.globs {
                    let mut full = glob.clone();
                    full.extend_from_slice(&segs[i..]);
                    if let found @ Res::Local(..) =
                        self.resolve_depth(krate, &module, &full, depth + 1)
                    {
                        return found;
                    }
                }
            }
            return Res::Unknown;
        }
        Res::Unknown
    }

    /// Объявление разрешённого пути.
    pub fn def(&self, res: &Res) -> Option<&Def> {
        match res {
            Res::Local(k, m, n) => self.defs.get(&(*k, m.clone(), n.clone())),
            _ => None,
        }
    }

    pub fn file_of(&self, res: &Res) -> Option<&File> {
        self.def(res).map(|d| &self.files[d.file])
    }

    pub fn pepe(&self) -> impl Iterator<Item = (usize, &File)> {
        self.files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.krate == Krate::Pepe)
    }

    /// Код редактора вне `pepe-ui` и `pepe-core`: `pepe` и его чистая часть `pepe-lib`.
    pub fn code(&self) -> impl Iterator<Item = (usize, &File)> {
        self.files
            .iter()
            .enumerate()
            .filter(|(_, f)| matches!(f.krate, Krate::Pepe | Krate::Lib))
    }

    /// Строки файла вне тестов: до первого `#[cfg(test)] mod .. { }`; файл-тест - 0.
    pub fn code_lines(&self, file: &File) -> usize {
        if file.test {
            return 0;
        }
        for item in &file.ast.items {
            if let Item::Mod(m) = item
                && m.content.is_some()
                && is_test(&m.attrs)
            {
                let start = m
                    .attrs
                    .iter()
                    .map(|a| line(a.span()))
                    .min()
                    .unwrap_or(line(m.span()));
                return start - 1;
            }
        }
        file.text.lines().count()
    }

    pub fn by_rel(&self, rel: &str) -> Option<&File> {
        self.files.iter().find(|f| f.rel == rel)
    }
}

fn collect_test_mods(
    items: &[Item],
    krate: Krate,
    module: &str,
    out: &mut BTreeSet<(Krate, String)>,
) {
    for item in items {
        if let Item::Mod(m) = item {
            let inner = join(module, &m.ident.to_string());
            match &m.content {
                None if is_test(&m.attrs) => {
                    out.insert((krate, inner));
                }
                Some((_, items)) => collect_test_mods(items, krate, &inner, out),
                None => {}
            }
        }
    }
}

fn flatten(tree: &UseTree, prefix: Vec<String>, uses: &mut Uses) {
    match tree {
        UseTree::Path(p) => {
            let mut next = prefix;
            next.push(p.ident.to_string());
            flatten(&p.tree, next, uses);
        }
        UseTree::Name(n) => {
            let name = n.ident.to_string();
            let mut full = prefix.clone();
            if name == "self" {
                if let Some(last) = prefix.last() {
                    uses.names.insert(last.clone(), full);
                }
                return;
            }
            full.push(name.clone());
            uses.names.insert(name, full);
        }
        UseTree::Rename(r) => {
            let mut full = prefix;
            if r.ident != "self" {
                full.push(r.ident.to_string());
            }
            uses.names.insert(r.rename.to_string(), full);
        }
        UseTree::Glob(_) => uses.globs.push(prefix),
        UseTree::Group(g) => {
            for tree in &g.items {
                flatten(tree, prefix.clone(), uses);
            }
        }
    }
}

/// Все пути `use` элемента: (путь сегментами, видим ли снаружи).
pub fn use_paths(tree: &UseTree) -> Vec<Vec<String>> {
    let mut uses = Uses::default();
    flatten(tree, Vec::new(), &mut uses);
    let mut out: Vec<Vec<String>> = uses.names.into_values().collect();
    out.extend(uses.globs);
    out
}

pub fn attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

/// Обходит элементы с вложенными `mod { }`: элемент и тестовый ли он.
pub fn walk<'a>(items: &'a [Item], test: bool, f: &mut dyn FnMut(&'a Item, bool)) {
    for item in items {
        let test = test || is_test(attrs(item));
        f(item, test);
        if let Item::Mod(m) = item
            && let Some((_, inner)) = &m.content
        {
            walk(inner, test, f);
        }
    }
}

/// Последний сегмент пути типа (`&`, `&mut` сняты).
pub fn last_ident(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        syn::Type::Reference(r) => last_ident(&r.elem),
        syn::Type::Paren(p) => last_ident(&p.elem),
        syn::Type::Group(g) => last_ident(&g.elem),
        _ => None,
    }
}

pub fn segs(path: &syn::Path) -> Vec<String> {
    path.segments.iter().map(|s| s.ident.to_string()).collect()
}

/// Выражения в скобках макроса (`assert!`, `format!`, `matches!` - первое): синтаксис не видит
/// внутрь макросов, проверкам нужно и то, что в них.
pub fn macro_exprs(mac: &syn::Macro) -> Vec<syn::Expr> {
    use syn::parse::{ParseStream, Parser};
    let all = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
    if let Ok(list) = all.parse2(mac.tokens.clone()) {
        return list.into_iter().collect();
    }
    let first = |input: ParseStream| -> syn::Result<syn::Expr> {
        let e: syn::Expr = input.parse()?;
        let _: proc_macro2::TokenStream = input.parse()?;
        Ok(e)
    };
    first.parse2(mac.tokens.clone()).into_iter().collect()
}
