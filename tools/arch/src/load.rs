//! Замороженные списки: константы `frozen.rs` (разбор `syn`), блоки 3.11 `frozen` и `types`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use syn::{Expr, Item, Lit};

/// Значение константы `frozen.rs`.
#[derive(Clone, Debug)]
enum Value {
    Str(String),
    Int(usize),
    List(Vec<Value>),
}

impl Value {
    fn of(expr: &Expr) -> Result<Value, String> {
        match expr {
            Expr::Lit(lit) => match &lit.lit {
                Lit::Str(s) => Ok(Value::Str(s.value())),
                Lit::Int(i) => i.base10_parse().map(Value::Int).map_err(|e| e.to_string()),
                _ => Err("литерал не строка и не число".into()),
            },
            Expr::Reference(r) => Value::of(&r.expr),
            Expr::Array(a) => a
                .elems
                .iter()
                .map(Value::of)
                .collect::<Result<_, _>>()
                .map(Value::List),
            Expr::Tuple(t) => t
                .elems
                .iter()
                .map(Value::of)
                .collect::<Result<_, _>>()
                .map(Value::List),
            Expr::Paren(p) => Value::of(&p.expr),
            _ => Err("ожидались строка, число, список или кортеж".into()),
        }
    }

    fn text(&self) -> String {
        match self {
            Value::Str(s) => s.clone(),
            Value::Int(i) => i.to_string(),
            Value::List(_) => String::new(),
        }
    }

    fn items(&self) -> Vec<Value> {
        match self {
            Value::List(items) => items.clone(),
            other => vec![other.clone()],
        }
    }
}

/// Поля варианта или структуры в заморозке.
#[derive(Clone, Debug, PartialEq)]
pub enum Fields {
    Unit,
    Tuple(Vec<String>),
    Named(Vec<(String, String)>),
}

impl Fields {
    pub fn types(&self) -> Vec<String> {
        match self {
            Fields::Unit => Vec::new(),
            Fields::Tuple(types) => types.clone(),
            Fields::Named(fields) => fields.iter().map(|(_, t)| t.clone()).collect(),
        }
    }
}

/// Тип блока `types` или список-тип блока `frozen`.
#[derive(Clone, Debug)]
pub enum Spec {
    Struct(Vec<(String, String)>),
    Enum(Vec<(String, Fields)>),
    Alias(String),
}

impl Spec {
    /// Все типы полей текстом.
    pub fn field_types(&self) -> Vec<String> {
        match self {
            Spec::Struct(fields) => fields.iter().map(|(_, t)| t.clone()).collect(),
            Spec::Enum(variants) => variants.iter().flat_map(|(_, f)| f.types()).collect(),
            Spec::Alias(t) => vec![t.clone()],
        }
    }
}

pub struct Frozen {
    /// Строки блока `frozen`: ключ -> значение текстом.
    pub raw: BTreeMap<String, String>,
    /// Типы блока `types` и списки-типы блока `frozen` (`Fact`, `Effect`, `Cx`, ...).
    pub types: BTreeMap<String, Spec>,
    /// Непрозрачные: имя -> откуда.
    pub opaque: BTreeMap<String, String>,
    /// Методы `Measure`: имя -> (параметры без `self`, возврат).
    pub measure: Vec<(String, Vec<String>, String)>,
    pub modules: Vec<(String, String)>,
    pub places: BTreeMap<String, String>,
    /// Типы `код bebc3d6` (`CODE`): на своём месте из `places` они - лист замыкания К13.
    pub code: BTreeSet<String>,
    pub chains: Vec<String>,
    pub order: Vec<String>,
    pub done: Vec<String>,
    pub private: Vec<String>,
    pub app_fields: Vec<String>,
    pub limits: BTreeMap<String, usize>,
    pub cells: Vec<String>,
    /// `файл::ИМЯ` статических с внутренней изменяемостью (К7), сокращается.
    pub statics: Vec<String>,
    /// Имя до деления -> имя протокола (`Lang` -> `Parse`), сверка трасс (3.12).
    pub synonyms: Vec<(String, String)>,
    /// Переведённые владельцы: их открытые `&mut self` методы вне модуля - мимо сообщений.
    pub translated: Vec<String>,
    pub long: Vec<String>,
    pub counts: BTreeMap<String, usize>,
    pub ratchet: BTreeMap<(String, String), usize>,
}

/// Делит `text` по `sep` вне скобок.
pub fn split_top(text: &str, sep: char) -> Vec<String> {
    let (mut depth, mut cur, mut out) = (0i32, String::new(), Vec::new());
    for ch in text.chars() {
        match ch {
            '(' | '{' | '<' | '[' => depth += 1,
            ')' | '}' | ']' => depth -= 1,
            '>' if !cur.ends_with('-') => depth -= 1,
            _ => {}
        }
        if ch == sep && depth == 0 {
            if !cur.trim().is_empty() {
                out.push(cur.trim().to_string());
            }
            cur.clear();
            continue;
        }
        cur.push(ch);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// `Name`, `Name(T, ..)`, `Name { f: T, .. }` -> имя и поля.
pub fn variant(text: &str) -> (String, Fields) {
    let text = text.trim();
    let end = text
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    let (name, rest) = (text[..end].to_string(), text[end..].trim());
    let fields = if let Some(body) = rest.strip_prefix('{').and_then(|r| r.strip_suffix('}')) {
        Fields::Named(
            split_top(body, ',')
                .iter()
                .map(|f| {
                    let (k, v) = f.split_once(':').unwrap_or((f, ""));
                    (k.trim().to_string(), v.trim().to_string())
                })
                .collect(),
        )
    } else if let Some(body) = rest.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        Fields::Tuple(split_top(body, ','))
    } else {
        Fields::Unit
    };
    (name, fields)
}

fn named(body: &str) -> Vec<(String, String)> {
    split_top(body, ',')
        .iter()
        .map(|f| {
            let (k, v) = f.split_once(':').unwrap_or((f, ""));
            (k.trim().to_string(), v.trim().to_string())
        })
        .collect()
}

fn consts(path: &Path, into: &mut BTreeMap<String, Value>) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file = syn::parse_file(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    for item in file.items {
        if let Item::Const(c) = item {
            let value =
                Value::of(&c.expr).map_err(|e| format!("{}: {}: {e}", path.display(), c.ident))?;
            into.insert(c.ident.to_string(), value);
        }
    }
    Ok(())
}

impl Frozen {
    /// Константы файлов по порядку: поздний файл заменяет константы раннего с тем же именем.
    pub fn load(paths: &[&Path]) -> Result<Frozen, String> {
        let mut c = BTreeMap::new();
        for path in paths {
            consts(path, &mut c)?;
        }
        let get = |name: &str| c.get(name).cloned().unwrap_or(Value::List(Vec::new()));
        let strings = |name: &str| {
            get(name)
                .items()
                .iter()
                .map(Value::text)
                .collect::<Vec<_>>()
        };
        let pairs = |name: &str| {
            get(name)
                .items()
                .iter()
                .map(|v| {
                    let v = v.items();
                    (v[0].text(), v.get(1).map(Value::text).unwrap_or_default())
                })
                .collect::<Vec<_>>()
        };
        let number = |v: &Value| match v {
            Value::Int(i) => *i,
            _ => 0,
        };
        let mut frozen = Frozen {
            raw: BTreeMap::new(),
            types: BTreeMap::new(),
            opaque: BTreeMap::new(),
            measure: Vec::new(),
            modules: pairs("MODULES"),
            places: pairs("PLACES").into_iter().collect(),
            code: pairs("CODE").into_iter().map(|(name, _)| name).collect(),
            chains: strings("CHAINS"),
            order: strings("ORDER"),
            done: strings("DONE"),
            private: strings("PRIVATE"),
            app_fields: strings("APP_FIELDS"),
            limits: get("LIMITS")
                .items()
                .iter()
                .map(|v| (v.items()[0].text(), number(&v.items()[1])))
                .collect(),
            cells: strings("CELLS"),
            statics: strings("STATICS"),
            synonyms: pairs("SYNONYMS"),
            translated: strings("TRANSLATED"),
            long: strings("LONG"),
            counts: get("COUNTS")
                .items()
                .iter()
                .map(|v| (v.items()[0].text(), number(&v.items()[1])))
                .collect(),
            ratchet: get("RATCHET")
                .items()
                .iter()
                .map(|v| {
                    let v = v.items();
                    ((v[0].text(), v[1].text()), number(&v[2]))
                })
                .collect(),
        };
        for line in get("FROZEN").text().lines() {
            if let Some((key, value)) = line.split_once(':') {
                frozen
                    .raw
                    .insert(key.trim().to_string(), value.trim().to_string());
            }
        }
        frozen.parse_types(&get("TYPES").text(), &get("CODE"))?;
        Ok(frozen)
    }

    fn parse_types(&mut self, block: &str, code: &Value) -> Result<(), String> {
        let code: BTreeMap<String, String> = code
            .items()
            .iter()
            .map(|v| {
                (
                    v.items()[0].text(),
                    v.items().get(2).map(Value::text).unwrap_or_default(),
                )
            })
            .collect();
        for line in block.lines() {
            let Some((name, body)) = line.split_once('=') else {
                continue;
            };
            let (name, body) = (name.trim().to_string(), body.trim());
            if name == "Непрозрачные" {
                for entry in split_top(body, ',') {
                    let (n, from) = entry.split_once(' ').unwrap_or((&entry, ""));
                    let from = from.trim().trim_start_matches('(').trim_end_matches(')');
                    self.opaque.insert(n.to_string(), from.to_string());
                }
                continue;
            }
            let body = if body.starts_with("код ") {
                code.get(&name)
                    .cloned()
                    .ok_or_else(|| format!("frozen.rs: тип {name} `код` без полей в CODE"))?
            } else {
                body.to_string()
            };
            self.types.insert(name, spec(&body));
        }
        for (name, body) in &code {
            self.types.entry(name.clone()).or_insert_with(|| spec(body));
        }
        for key in [
            "Fact", "Effect", "Audience", "Keep", "WindowOp", "PaintOp", "Answer", "Layer",
        ] {
            if let Some(raw) = self.raw.get(key) {
                let variants = split_top(raw, ',').iter().map(|v| variant(v)).collect();
                self.types.insert(key.to_string(), Spec::Enum(variants));
            }
        }
        for key in ["Cx", "Geometry"] {
            if let Some(raw) = self.raw.get(key) {
                self.types.insert(key.to_string(), Spec::Struct(named(raw)));
            }
        }
        if let Some(raw) = self.raw.get("Measure") {
            for method in split_top(raw, ',') {
                let (sig, ret) = method.split_once('→').unwrap_or((&method, ""));
                let (name, params) = sig.split_once('(').unwrap_or((sig, ")"));
                let params = params.trim().trim_end_matches(')');
                self.measure.push((
                    name.trim().to_string(),
                    split_top(params, ','),
                    ret.trim().to_string(),
                ));
            }
        }
        Ok(())
    }

    /// Имена списка блока `frozen` (первое слово каждого элемента).
    pub fn names(&self, key: &str) -> Vec<String> {
        self.raw
            .get(key)
            .map(|raw| split_top(raw, ',').iter().map(|v| variant(v).0).collect())
            .unwrap_or_default()
    }

    /// Элементы списка блока `frozen` целиком (пути, `Mouse::text_press`).
    pub fn list(&self, key: &str) -> Vec<String> {
        self.raw
            .get(key)
            .map(|raw| split_top(raw, ','))
            .unwrap_or_default()
    }

    pub fn number(&self, key: &str) -> usize {
        self.raw
            .get(key)
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0)
    }

    pub fn components(&self) -> Vec<String> {
        self.names("Компоненты")
    }

    /// Владелец факта `fact` по строкам "Факты <владелец>".
    pub fn fact_owner(&self, fact: &str) -> Option<String> {
        self.raw.keys().find_map(|key| {
            let owner = key.strip_prefix("Факты ")?;
            self.names(key)
                .iter()
                .any(|v| v == fact)
                .then(|| owner.to_string())
        })
    }

    /// Варианты перечисления заморозки.
    pub fn variants(&self, name: &str) -> Vec<(String, Fields)> {
        match self.types.get(name) {
            Some(Spec::Enum(v)) => v.clone(),
            _ => Vec::new(),
        }
    }

    /// Отвечающий -> тип его ответа (`Answer: Popup(PopupAnswer), ..`).
    pub fn responders(&self) -> Vec<(String, String)> {
        self.variants("Answer")
            .into_iter()
            .map(|(name, fields)| (name, fields.types().first().cloned().unwrap_or_default()))
            .collect()
    }

    /// Ограничения "Только <кто>: <методы>" для `Cx.measure`: метод -> кто.
    pub fn only(&self) -> Vec<(String, Vec<String>)> {
        let mut out = Vec::new();
        for (key, value) in &self.raw {
            if let Some(who) = key.strip_prefix("Только ") {
                let who: Vec<String> = who.split(',').map(|w| w.trim().to_string()).collect();
                for method in split_top(value, ',') {
                    out.push((method, who.clone()));
                }
            }
        }
        out
    }

    pub fn limit(&self, key: &str) -> usize {
        self.limits.get(key).copied().unwrap_or(usize::MAX)
    }

    /// Задача, которую сейчас делают: первая в порядке не слитая.
    pub fn current(&self) -> usize {
        self.order
            .iter()
            .position(|t| !self.done.contains(t))
            .unwrap_or(self.order.len())
    }
}

fn spec(body: &str) -> Spec {
    let body = body.trim();
    if let Some(inner) = body.strip_prefix('{').and_then(|b| b.strip_suffix('}')) {
        return Spec::Struct(named(inner));
    }
    if body.starts_with('(') || body.starts_with('[') || body.starts_with('&') {
        return Spec::Alias(body.to_string());
    }
    Spec::Enum(split_top(body, '|').iter().map(|v| variant(v)).collect())
}
