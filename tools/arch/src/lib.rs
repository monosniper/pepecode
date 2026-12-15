//! `pepe-arch`: критерии К1-К19 плана "App без бога" (раздел 4) по исходникам, разбор `syn`.

mod access;
mod channels;
mod closure;
mod edges;
mod leaves;
pub mod load;
mod marks;
pub mod model;
pub mod next;
mod plain;
pub mod protocols;
mod ratchet;
mod scenarios;
mod types;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub use leaves::{BEGIN, END};
use load::Frozen;
use model::{File, Model};

/// Нарушение: критерий, файл и строка, ключ храповика (по умолчанию файл), что не так.
#[derive(Clone, Debug)]
pub struct Finding {
    pub k: &'static str,
    pub file: String,
    pub line: usize,
    pub key: String,
    pub text: String,
}

impl Finding {
    pub fn new(k: &'static str, file: &str, line: usize, text: impl Into<String>) -> Finding {
        Finding {
            k,
            file: file.to_string(),
            line,
            key: file.to_string(),
            text: text.into(),
        }
    }

    pub fn keyed(mut self, key: impl Into<String>) -> Finding {
        self.key = key.into();
        self
    }
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}: {}", self.file, self.line, self.k, self.text)
    }
}

/// Строка таблицы К1-К19.
pub struct Row {
    pub k: &'static str,
    pub value: String,
    pub limit: String,
}

/// Число для храповика: имя в `COUNTS`, значение, растёт ли (прогресс) или только уменьшается.
pub struct Count {
    pub name: &'static str,
    pub value: usize,
    pub up: bool,
}

#[derive(Default)]
pub struct Found {
    pub findings: Vec<Finding>,
    pub rows: Vec<Row>,
    pub counts: Vec<Count>,
    /// Матрицы К14/К19 текстом (таблицы `ARCHITECTURE.md`).
    pub matrix: String,
}

impl Found {
    pub fn row(&mut self, k: &'static str, value: impl ToString, limit: impl ToString) {
        self.rows.push(Row {
            k,
            value: value.to_string(),
            limit: limit.to_string(),
        });
    }

    pub fn count(&mut self, name: &'static str, value: usize, up: bool) {
        self.counts.push(Count { name, value, up });
    }

    pub fn push(&mut self, finding: Finding) {
        self.findings.push(finding);
    }
}

pub struct Report {
    pub rows: Vec<Row>,
    pub errors: Vec<Finding>,
    pub matrix: String,
    /// Нынешние храповики текстом `COUNTS`/`RATCHET` для `frozen.rs`.
    pub ratchets: String,
}

/// Путь места из `PLACES` от корня: от `crates/pepe/src`, у типов `pepe-lib` - записан целиком.
pub fn rel_of(place: &str) -> String {
    match place.starts_with("crates/") {
        true => place.to_owned(),
        false => format!("crates/pepe/src/{place}"),
    }
}

/// Чей файл: компонент, нейтральный, `app/`, `frame/`, `scenarios/`, корень крейта, ничей.
#[derive(Clone, Debug, PartialEq)]
pub enum Owner {
    Component(String, String),
    Neutral(String),
    App,
    Frame,
    Scenarios,
    Root,
    None,
}

/// Совпадает ли путь `local` (от `src`) с модулем или файлом `entry`.
pub fn under(local: &str, entry: &str) -> bool {
    if entry.ends_with(".rs") {
        return local == entry;
    }
    local == format!("{entry}.rs") || local.starts_with(&format!("{entry}/"))
}

pub struct Ctx<'a> {
    pub model: &'a Model,
    pub frozen: &'a Frozen,
    pub roots: Vec<PathBuf>,
}

impl Ctx<'_> {
    pub fn owner(&self, file: &File) -> Owner {
        match file.krate {
            model::Krate::Pepe => self.owner_local(&file.local),
            // Чистая часть целиком нейтральна; строки - по каталогу верхнего уровня.
            model::Krate::Lib => {
                let top = file.local.split('/').next().unwrap_or_default();

                Owner::Neutral(format!("crates/lib/src/{top}"))
            }
            _ => Owner::None,
        }
    }

    pub fn owner_local(&self, local: &str) -> Owner {
        for (prefix, owner) in [
            ("app/", Owner::App),
            ("frame/", Owner::Frame),
            ("scenarios/", Owner::Scenarios),
        ] {
            if local.starts_with(prefix) {
                return owner;
            }
        }
        if local == "main.rs" || local == "measure.rs" {
            return Owner::Root;
        }
        let mut best: Option<(usize, Owner)> = None;
        for (part, path) in &self.frozen.modules {
            if under(local, path) && best.as_ref().is_none_or(|(len, _)| path.len() > *len) {
                best = Some((path.len(), Owner::Component(part.clone(), path.clone())));
            }
        }
        for entry in self.frozen.list("Нейтральные") {
            let len = entry.trim_end_matches(".rs").len();
            if under(local, &entry) && best.as_ref().is_none_or(|(l, _)| len >= *l) {
                best = Some((len, Owner::Neutral(entry)));
            }
        }
        best.map_or(Owner::None, |(_, owner)| owner)
    }

    /// Компонент файла, если файл - его модуль.
    pub fn part(&self, file: &File) -> Option<String> {
        match self.owner(file) {
            Owner::Component(part, _) => Some(part),
            _ => None,
        }
    }

    pub fn module_path(&self, part: &str) -> Option<&str> {
        self.frozen
            .modules
            .iter()
            .find(|(p, _)| p == part)
            .map(|(_, m)| m.as_str())
    }

    pub fn read(&self, rel: &str) -> Option<String> {
        self.roots
            .iter()
            .rev()
            .find_map(|r| std::fs::read_to_string(r.join(rel)).ok())
    }
}

/// Пути к `frozen.rs`: свой корня и дополнительные (образцы) - поздний заменяет константы раннего.
pub fn frozen_paths(root: &Path, extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = vec![root.join("tools/arch/src/frozen.rs")];
    out.extend(extra.iter().cloned());
    out
}

/// Проверка дерева `roots` (поздний корень заменяет файлы раннего) по заморозке `frozen`.
pub fn check(roots: &[PathBuf], frozen: &[PathBuf]) -> Result<Report, String> {
    let paths: Vec<&Path> = frozen
        .iter()
        .map(PathBuf::as_path)
        .filter(|p| p.exists())
        .collect();
    let frozen = Frozen::load(&paths)?;
    let model = Model::load(roots)?;
    let ctx = Ctx {
        model: &model,
        frozen: &frozen,
        roots: roots.to_vec(),
    };
    let mut found = Found::default();
    plain::check(&ctx, &mut found);
    access::check(&ctx, &mut found);
    types::check(&ctx, &mut found);
    edges::check(&ctx, &mut found);
    scenarios::check(&ctx, &mut found);
    channels::check(&ctx, &mut found);
    Ok(ratchet::settle(&ctx, found))
}

/// Номера критериев по порядку для таблицы.
pub const KS: [&str; 19] = [
    "К1", "К2", "К3", "К4", "К5", "К6", "К7", "К8", "К9", "К10", "К11", "К12", "К13", "К14", "К15",
    "К16", "К17", "К18", "К19",
];

pub fn table(report: &Report) -> String {
    let mut by_k: BTreeMap<&str, usize> = BTreeMap::new();
    for e in &report.errors {
        *by_k.entry(e.k).or_default() += 1;
    }
    let mut out = String::from("| К | число | предел | да/нет |\n|---|---|---|---|\n");
    for k in KS {
        let rows: Vec<_> = report.rows.iter().filter(|r| r.k == k).collect();
        let errors = by_k.get(k).copied().unwrap_or(0);
        let ok = if errors == 0 {
            "да".to_string()
        } else {
            format!("нет ({errors})")
        };
        if rows.is_empty() {
            out.push_str(&format!("| {k} | - | - | {ok} |\n"));
        }
        for row in rows {
            out.push_str(&format!("| {k} | {} | {} | {ok} |\n", row.value, row.limit));
        }
    }
    out
}
