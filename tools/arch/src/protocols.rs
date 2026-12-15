//! `pepe-arch protocols`: сверка протоколов `docs/protocols/` с заморозкой и между собой
//! (перенос `check_protocols.py`), плюс `msg-<x>.md` против `enum <X>Msg` приватных компонентов и
//! `TRACE` сценариев против трасс протоколов.
//!
//! 1. Каждое `<X>Msg::<V>` в `C*.md` и `msg-*.md` и каждое `to(.., X, "V")`/`reply(X, "V")` трасс есть
//!    в таблице `msg-<x>.md` (`Answered` - у всех, кроме компонентов ввода).
//! 2. Каждая функция задач цепочек из `appendix.md` покрыта ровно одним протоколом.
//! 3. К14 по таблицам шагов: адресатов ≤ предела, у службы исходящих, кроме "Вход действий", нет.
//!    К19: листья входа по таблицам `msg-*.md` ≤ "Листьев входа".
//! 4. Заморозка вглубь: имена и поля вариантов `Fact`, ответов, `Effect`, `WindowOp`, `PaintOp`,
//!    `Layer`, поля `Cx`/`Geometry`, методы `Measure`; типы 3.11 - из заморозки, непрозрачных, `std`.
//! 5. Билеты: `Asker<X>` - только в `msg-x.md`; ответ - после вопроса; `Answered` - от спрошенных.
//! 7. Трассы - грамматика 3.12.
//! 8. Держатель копий текстов слушает `Resynced`.
//! 9. Устаревшие имена - ошибка с причиной.
//! 10. Отправитель записан в "Кто шлёт".
//! 11. Сообщение шага - получателю из "Кому".
//! 12. Виды ответов; сообщения с билетом - от спрашивающих.
//! 13. Обстановка в заголовке трассы.
//! 14. `Cx.measure` из "Только ..".
//! 15. "Ввод несколько" названы в C26/C27.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use quote::ToTokens;
use regex::Regex;

use crate::load::{Fields, Frozen, Spec};
use crate::model::{DefItem, Krate, Model};
use crate::{Ctx, frozen_paths};

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("регулярное выражение")
}

/// Делит по `sep` вне скобок (как `split_top` в `check_protocols.py`).
fn split_py(text: &str, sep: char) -> Vec<String> {
    let (mut depth, mut cur, mut out) = (0i32, String::new(), Vec::new());
    for ch in text.chars() {
        if "({<[".contains(ch) {
            depth += 1;
        } else if ")}>]".contains(ch) {
            depth -= 1;
        }
        if ch == sep && depth == 0 {
            out.push(cur.trim().to_string());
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

fn first_word(text: &str) -> Option<String> {
    let t = text.trim_start();
    let end = t
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(t.len());
    (end > 0).then(|| t[..end].to_string())
}

fn top_names(text: &str) -> BTreeSet<String> {
    split_py(text, ',')
        .iter()
        .filter_map(|x| first_word(x))
        .collect()
}

fn words(text: &str) -> Vec<String> {
    re(r"\w+")
        .find_iter(text)
        .map(|m| m.as_str().to_string())
        .collect()
}

fn payload(v: &str) -> String {
    let t = v.trim_start();
    let end = t
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(t.len());
    t[end..].chars().filter(|c| !c.is_whitespace()).collect()
}

fn field_spec(col: &str) -> String {
    let col = col.trim().replace("\\|", "|");
    re(r"^`([^`]*)`")
        .captures(&col)
        .map(|c| c[1].to_string())
        .unwrap_or_default()
}

/// Убирает последний столбец ("Вместо") строк таблиц.
fn strip_instead(text: &str) -> String {
    re(r"(?m)^(\|.*\|)[^|\n]*\|\s*$")
        .replace_all(text, "$1")
        .to_string()
}

struct Doc {
    path: String,
    text: String,
}

impl Doc {
    fn at(&self, pos: usize) -> String {
        format!(
            "{}:{}",
            self.path,
            self.text[..pos].matches('\n').count() + 1
        )
    }
}

/// Перечисление заморозки: вариант -> имена полей (у кортежных - `None`).
fn enum_fields(frozen: &Frozen, name: &str) -> Option<BTreeMap<String, Option<BTreeSet<String>>>> {
    match frozen.types.get(name)? {
        Spec::Enum(vs) => Some(
            vs.iter()
                .map(|(n, f)| {
                    let names = match f {
                        Fields::Named(fs) => Some(fs.iter().map(|(k, _)| k.clone()).collect()),
                        _ => None,
                    };
                    (n.clone(), names)
                })
                .collect(),
        ),
        _ => None,
    }
}

fn struct_fields(frozen: &Frozen, name: &str) -> Option<BTreeSet<String>> {
    match frozen.types.get(name)? {
        Spec::Struct(fs) => Some(fs.iter().map(|(k, _)| k.clone()).collect()),
        _ => None,
    }
}

const STD: &[&str] = &[
    "PathBuf",
    "Path",
    "String",
    "Vec",
    "Option",
    "Result",
    "Arc",
    "Box",
    "Range",
    "Instant",
    "Duration",
    "SystemTime",
    "HashMap",
    "BTreeMap",
    "HashSet",
    "Some",
    "None",
    "Ok",
    "Err",
];
const FORBIDDEN: &[&str] = &[
    "dyn",
    "Fn",
    "FnOnce",
    "FnMut",
    "Rc",
    "Weak",
    "RefCell",
    "Cell",
    "OnceCell",
    "Mutex",
    "RwLock",
    "Sender",
    "SyncSender",
    "Receiver",
    "impl",
];

/// Отвечающие с вариантом ответа: (отвечающий, имена полей или `None` у кортежного).
type Kinds = Vec<(String, Option<BTreeSet<String>>)>;

pub struct Outcome {
    pub errors: Vec<String>,
    pub summary: String,
    pub verbose: Vec<String>,
}

/// Проверка протоколов корня `root` по его `frozen.rs`.
pub fn check(root: &std::path::Path) -> Result<Outcome, String> {
    let paths = frozen_paths(root, &[]);
    let frozen = Frozen::load(&paths.iter().map(PathBuf::as_path).collect::<Vec<_>>())?;
    let model = Model::load(&[root.to_path_buf()])?;
    let ctx = Ctx {
        model: &model,
        frozen: &frozen,
        roots: vec![root.to_path_buf()],
    };
    let mut p = Protocols::new(&ctx)?;
    p.run();
    Ok(Outcome {
        summary: format!(
            "протоколов {}, msg {}, функций цепочек {}, типов в заморозке {}, ошибок {}",
            p.protos.len(),
            p.msgs.len(),
            p.chain_fns,
            frozen.types.len(),
            p.errors.len()
        ),
        errors: p.errors,
        verbose: p.verbose,
    })
}

struct Protocols<'a> {
    ctx: &'a Ctx<'a>,
    f: &'a Frozen,
    protos: Vec<Doc>,
    msgs: Vec<Doc>,
    appendix: String,
    errors: Vec<String>,
    verbose: Vec<String>,
    chain_fns: usize,
    parts: BTreeSet<String>,
    /// Вариант ответа -> (отвечающий, имена полей или `None`).
    answer_variants: BTreeMap<String, Kinds>,
    responders: BTreeMap<String, String>,
    variants: BTreeMap<String, BTreeSet<String>>,
    senders_col: BTreeMap<String, BTreeMap<String, String>>,
    asker_variants: BTreeMap<String, BTreeSet<String>>,
}

fn comp_of(path: &str) -> String {
    path.rsplit_once("msg-")
        .map(|(_, r)| r.trim_end_matches(".md").to_string())
        .unwrap_or_default()
}

impl<'a> Protocols<'a> {
    fn new(ctx: &'a Ctx<'a>) -> Result<Protocols<'a>, String> {
        let dir = ctx
            .roots
            .last()
            .cloned()
            .unwrap_or_default()
            .join("docs/protocols");
        let mut protos = Vec::new();
        let mut msgs = Vec::new();
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let text = std::fs::read_to_string(entry.path()).map_err(|e| e.to_string())?;
            let doc = Doc {
                path: format!("docs/protocols/{name}"),
                text,
            };
            if name.starts_with('C') && name.ends_with(".md") {
                protos.push(doc);
            } else if name.starts_with("msg-") {
                msgs.push(doc);
            }
        }
        let num = |d: &Doc| {
            d.path
                .trim_start_matches("docs/protocols/C")
                .trim_end_matches(".md")
                .parse::<usize>()
                .unwrap_or(0)
        };
        protos.sort_by_key(num);
        msgs.sort_by(|a, b| a.path.cmp(&b.path));
        let appendix = std::fs::read_to_string(dir.join("appendix.md")).unwrap_or_default();
        let f = ctx.frozen;
        let mut answer_variants: BTreeMap<String, Kinds> = BTreeMap::new();
        let responders: BTreeMap<String, String> = f.responders().into_iter().collect();
        let mut errors = Vec::new();
        for (resp, tname) in &responders {
            match enum_fields(f, tname) {
                Some(vs) => {
                    for (v, fields) in vs {
                        answer_variants
                            .entry(v)
                            .or_default()
                            .push((resp.clone(), fields));
                    }
                }
                None => errors.push(format!(
                    "frozen.rs 3.11: тип ответа {tname} не перечисление в types"
                )),
            }
        }
        Ok(Protocols {
            ctx,
            f,
            protos,
            msgs,
            appendix,
            errors,
            verbose: Vec::new(),
            chain_fns: 0,
            parts: f.components().into_iter().collect(),
            answer_variants,
            responders,
            variants: BTreeMap::new(),
            senders_col: BTreeMap::new(),
            asker_variants: BTreeMap::new(),
        })
    }

    fn set(&self, key: &str) -> BTreeSet<String> {
        self.f.names(key).into_iter().collect()
    }

    fn err(&mut self, text: String) {
        self.errors.push(text);
    }

    fn docs(&self) -> impl Iterator<Item = &Doc> {
        self.protos.iter().chain(self.msgs.iter())
    }

    fn run(&mut self) {
        self.frozen_types();
        self.stale();
        self.messages();
        self.leaves();
        self.answer_kinds();
        self.deep();
        self.tickets();
        self.traces();
        self.resynced();
        self.coverage();
        self.addressees();
        self.steps();
        self.measure();
        self.several();
        self.private_msgs();
        self.scenarios();
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

mod names;
mod steps;
mod tables;

/// Перечисления кода `pepe` и `pepe_ui`: имя -> варианты текстом (`Glide(f64)`).
fn code_enums(model: &Model) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for (key, def) in &model.defs {
        if !matches!(key.0, Krate::Pepe | Krate::Lib | Krate::Ui) {
            continue;
        }
        if let DefItem::Enum(e) = &def.item {
            let variants = e
                .variants
                .iter()
                .map(|v| format!("{}{}", v.ident, v.fields.to_token_stream()))
                .collect();
            out.entry(key.2.clone()).or_insert(variants);
        }
    }
    out
}
