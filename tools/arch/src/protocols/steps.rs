//! Шаги протоколов: покрытие функций, адресаты К14, "Кто шлёт", "Кому", `Cx.measure`, "Ввод
//! несколько", `msg-<x>.md` приватных против кода, сценарии против трасс.

use std::collections::{BTreeMap, BTreeSet};

use syn::Item;

use super::{Protocols, comp_of, re, words};
use crate::Found;
use crate::model::walk;

impl Protocols<'_> {
    /// 2. Каждая функция задач цепочек (`appendix.md`) покрыта ровно одним протоколом.
    pub(super) fn coverage(&mut self) {
        let mut fn_task: BTreeMap<(String, String), String> = BTreeMap::new();
        let line_re = re(r"(?m)^- \*\*(\S+)\*\* \(\d+ строк\): (.*)$");
        let pair_re = re(r"`([^`]+)`: ([^;]+)");
        for c in line_re.captures_iter(&self.appendix) {
            for p in pair_re.captures_iter(&c[2]) {
                for n in p[2].split(',') {
                    fn_task.insert((p[1].to_string(), n.trim().to_string()), c[1].to_string());
                }
            }
        }
        let task_re = re(r"Т\d+[а-я]?");
        let cov_re = re(r"(?ms)^(?:Функции route|Покрытие функций)\s*(?:\([^)\n]*\))?(.*)");
        let skip_re = re(r"Связанное|Остальные|^- Вне |^Не моё");
        let name_re = re(r"`(?:[\w/.]+::)?(\w+)`");
        let mut chain_tasks = BTreeSet::new();
        let mut per: Vec<(String, BTreeSet<String>, BTreeSet<String>)> = Vec::new();
        let mut out = Vec::new();
        for doc in &self.protos {
            let head = doc.text.lines().next().unwrap_or("");
            let after = head.split_once("Задача:").map_or("", |(_, r)| r);
            let tasks_part = after.split("Группа").next().unwrap_or("");
            let tasks: BTreeSet<String> = task_re
                .find_iter(tasks_part)
                .map(|m| m.as_str().to_string())
                .collect();
            chain_tasks.extend(tasks.iter().cloned());
            let cov = match cov_re.captures(&doc.text) {
                None => {
                    out.push(format!("{}: нет раздела \"Функции route\"", doc.path));
                    BTreeSet::new()
                }
                Some(c) => {
                    let kept: Vec<&str> = c[1].lines().filter(|l| !skip_re.is_match(l)).collect();
                    name_re
                        .captures_iter(&kept.join("\n"))
                        .map(|m| m[1].to_string())
                        .collect()
                }
            };
            per.push((doc.path.clone(), tasks, cov));
        }
        for ((f, n), task) in &fn_task {
            if !chain_tasks.contains(task) {
                continue;
            }
            self.chain_fns += 1;
            let by: Vec<&String> = per
                .iter()
                .filter(|(_, t, c)| t.contains(task) && c.contains(n))
                .map(|(p, ..)| p)
                .collect();
            if by.len() != 1 {
                out.push(format!(
                    "{f}::{n} ({task}): покрыта {} протоколами {by:?}",
                    by.len()
                ));
            }
        }
        self.errors.extend(out);
    }

    /// 3, 10. Рёбра из шагов и трасс: адресаты ≤ предела, службы, "Вход действий", "Кто шлёт".
    pub(super) fn addressees(&mut self) {
        let services: BTreeSet<String> = self.set("Службы");
        let outside = self.set("Вне предела");
        let act = self.set("Вход действий");
        let input = self.set("Ввод");
        let limit = self.f.number("Предел");
        let row_a = re(r"(?m)^\|\s*\d+[а-я]?\s*\|([^|\n]*)\|([^|\n]*)\|");
        let row_b = re(r"(?m)^\|\s*\d+[а-я]?\s*\|[^|\n]*\|[^|\n]*\|([^|\n]*)\|([^|\n]*)\|");
        let msg_re = re(r"\b([A-Z]\w*)Msg::(\w+)");
        let paren = re(r"\([^()]*\)");
        let seg_split = re(r";|\. ");
        let seg_owner = re(r"^\s*(\w+)(?: \([^)]*\))? -");
        let from_re = re(r"^[^;,]{0,40}?\bот `?(\w+)");
        let to_re = re(r#"\bto\((\w+), (\w+), "(\w+)"\)"#);
        let mut edges: BTreeMap<String, BTreeSet<(String, String)>> = BTreeMap::new();
        let mut where_from: BTreeMap<(String, String, String), String> = BTreeMap::new();
        for doc in &self.protos {
            let t = &doc.text;
            let mut pairs = Vec::new();
            for r in row_a.captures_iter(t) {
                let (mut what, mut who): (Vec<&str>, Vec<&str>) =
                    (r[1].split(" / ").collect(), r[2].split(" / ").collect());
                if what.len() != who.len() {
                    what = vec![r.get(1).map_or("", |m| m.as_str())];
                    who = vec![r.get(2).map_or("", |m| m.as_str())];
                }
                for (w, h) in what.iter().zip(who.iter()) {
                    for m in msg_re.captures_iter(w) {
                        if &m[2] == "Answered" {
                            continue;
                        }
                        let h = paren.replace_all(h, "");
                        for frm in words(&h).into_iter().filter(|x| self.parts.contains(x)) {
                            pairs.push((frm, m[1].to_string(), m[2].to_string()));
                        }
                    }
                }
            }
            for r in row_b.captures_iter(t) {
                let tos: Vec<String> = words(&r[1])
                    .into_iter()
                    .filter(|w| self.parts.contains(w))
                    .collect();
                let uniq: BTreeSet<&String> = tos.iter().collect();
                let who = (uniq.len() == 1).then(|| tos[0].clone());
                for seg in seg_split.split(&r[2]) {
                    let owner = seg_owner
                        .captures(seg)
                        .map(|c| c[1].to_string())
                        .filter(|o| self.parts.contains(o))
                        .or_else(|| who.clone());
                    let Some(owner) = owner else {
                        continue;
                    };
                    for m in msg_re.captures_iter(seg) {
                        let end = m.get(0).map_or(0, |x| x.end());
                        let frm = from_re
                            .captures(&seg[end..])
                            .map(|c| c[1].to_string())
                            .filter(|o| self.parts.contains(o))
                            .unwrap_or_else(|| owner.clone());
                        if &m[2] != "Answered" {
                            pairs.push((frm, m[1].to_string(), m[2].to_string()));
                        }
                    }
                }
            }
            for c in to_re.captures_iter(t) {
                if &c[3] != "Answered" {
                    pairs.push((c[1].to_string(), c[2].to_string(), c[3].to_string()));
                }
            }
            for (frm, to, var) in pairs {
                edges
                    .entry(frm.clone())
                    .or_default()
                    .insert((to.clone(), var.clone()));
                where_from
                    .entry((frm, to, var))
                    .or_insert_with(|| doc.path.clone());
            }
        }
        let mut out = Vec::new();
        for (frm, tv) in &edges {
            if outside.contains(frm) {
                continue;
            }
            let tos: BTreeSet<&String> = tv.iter().map(|(x, _)| x).collect();
            let bad: Vec<&&String> = tos
                .iter()
                .filter(|x| !self.parts.contains(**x) && !outside.contains(**x))
                .collect();
            if !bad.is_empty() {
                out.push(format!("К14: {frm} -> неизвестные {bad:?}"));
            }
            if services.contains(frm) {
                let extra: Vec<&(String, String)> = tv
                    .iter()
                    .filter(|(x, v)| {
                        x != frm && !(x == "Keymap" && v == "Act" && act.contains(frm))
                    })
                    .collect();
                if !extra.is_empty() {
                    out.push(format!(
                        "К14: служба {frm} шлёт не ответом и не \"Вход действий\": {extra:?}"
                    ));
                }
                continue;
            }
            let real: Vec<&&String> = tos
                .iter()
                .filter(|x| !services.contains(**x) && **x != frm)
                .collect();
            if real.len() > limit {
                out.push(format!(
                    "К14: у {frm} адресатов {} > {limit}: {real:?}",
                    real.len()
                ));
            }
            self.verbose.push(format!(
                "{frm} -> {}",
                real.iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        for (frm, tv) in &edges {
            for (to, var) in tv {
                if to == "Keymap" && var == "Act" && !act.contains(frm) && !outside.contains(frm) {
                    out.push(format!(
                        "К14: {frm} шлёт KeymapMsg::Act, а \"Вход действий\" - только {act:?}"
                    ));
                }
            }
        }
        let any_re = re(r"любой|тот же владелец");
        let table_re = re(r"Keymap-таблица|цикл");
        for ((frm, to, var), path) in &where_from {
            let Some(col) = self
                .senders_col
                .get(&to.to_lowercase())
                .and_then(|c| c.get(var))
            else {
                continue;
            };
            if frm == to || frm == "Цикл" || frm == "Исполнитель" || any_re.is_match(col)
            {
                continue;
            }
            if !words(col).contains(frm) && !(input.contains(frm) && table_re.is_match(col)) {
                let short: String = col.trim().chars().take(80).collect();
                out.push(format!("{path}: {frm} шлёт {to}Msg::{var}, а в msg-{}.md \"Кто шлёт\" его нет: {short}", to.to_lowercase()));
            }
        }
        self.errors.extend(out);
    }

    /// 11. Сообщение `<X>Msg::V` в столбце "Сообщение" - получатель `X` в столбце "Кому".
    pub(super) fn steps(&mut self) {
        let row = re(r"^\|\s*\d+[а-я]?\s*\|([^|]*)\|([^|]*)\|([^|]*)\|");
        let msg_re = re(r"\b([A-Z]\w*)Msg::(\w+)");
        let paren = re(r"\([^()]*\)");
        let mut out = Vec::new();
        for doc in &self.protos {
            for (ln, line) in doc.text.lines().enumerate() {
                let Some(m) = row.captures(line) else {
                    continue;
                };
                let (mut what, mut to): (Vec<&str>, Vec<&str>) =
                    (m[1].split(" / ").collect(), m[3].split(" / ").collect());
                if what.len() != to.len() {
                    what = vec![m.get(1).map_or("", |x| x.as_str())];
                    to = vec![m.get(3).map_or("", |x| x.as_str())];
                }
                for (w, k) in what.iter().zip(to.iter()) {
                    let ms: Vec<(String, String)> = msg_re
                        .captures_iter(w)
                        .map(|c| (c[1].to_string(), c[2].to_string()))
                        .collect();
                    let ks = words(&paren.replace_all(k, ""));
                    if ms.len() == 1
                        && ms[0].1 != "Answered"
                        && !ks.is_empty()
                        && !ks.contains(&ms[0].0)
                    {
                        let short: String = k.trim().chars().take(40).collect();
                        out.push(format!(
                            "{}:{}: {}Msg::{} - получатель {}, а в \"Кому\" {short}",
                            doc.path,
                            ln + 1,
                            ms[0].0,
                            ms[0].1,
                            ms[0].0
                        ));
                    }
                }
            }
        }
        self.errors.extend(out);
    }

    /// 14. `Cx.measure.<метод>` из "Только ..": получатель строки из списка.
    pub(super) fn measure(&mut self) {
        let only: BTreeMap<String, Vec<String>> = self.f.only().into_iter().collect();
        let row = re(r"^\|\s*\d+[а-я]?\s*\|[^|]*\|[^|]*\|([^|]*)\|([^|]*)\|");
        let call = re(r"\bCx\.measure\.(\w+)");
        let mut out = Vec::new();
        for doc in &self.protos {
            for (ln, line) in doc.text.lines().enumerate() {
                let Some(m) = row.captures(line) else {
                    continue;
                };
                let tos: BTreeSet<String> = words(&m[1])
                    .into_iter()
                    .filter(|w| self.parts.contains(w))
                    .collect();
                for c in call.captures_iter(&m[2]) {
                    if let Some(allowed) = only.get(&c[1])
                        && !tos.is_empty()
                        && !tos.iter().any(|t| allowed.contains(t))
                    {
                        out.push(format!(
                            "{}:{}: Cx.measure.{} - только {allowed:?}, а получатель {tos:?}",
                            doc.path,
                            ln + 1,
                            &c[1]
                        ));
                    }
                }
            }
        }
        self.errors.extend(out);
    }

    /// 15. "Ввод несколько": компоненты ввода, каждая функция названа в C26/C27.
    pub(super) fn several(&mut self) {
        let input = self.set("Ввод");
        let raw = self
            .f
            .raw
            .get("Ввод несколько")
            .cloned()
            .unwrap_or_default();
        let text: String = self
            .protos
            .iter()
            .filter(|d| d.path.ends_with("/C26.md") || d.path.ends_with("/C27.md"))
            .map(|d| d.text.as_str())
            .collect();
        for c in re(r"(\w+)::(\w+)").captures_iter(&raw) {
            if !input.contains(&c[1]) {
                self.err(format!(
                    "frozen.rs 3.11: \"Ввод несколько\": {} - не компонент ввода",
                    &c[1]
                ));
            }
            if !text.contains(&format!("`{}`", &c[2])) {
                self.err(format!(
                    "frozen.rs 3.11: \"Ввод несколько\": {}::{} не названа в C26/C27",
                    &c[1], &c[2]
                ));
            }
        }
    }

    /// Компонент из `PRIVATE`: варианты таблицы `msg-<x>.md` - ровно варианты `enum <X>Msg` в коде.
    pub(super) fn private_msgs(&mut self) {
        let mut out = Vec::new();
        for part in &self.f.private {
            let comp = part.to_lowercase();
            let Some(doc) = self.msgs.iter().find(|d| comp_of(&d.path) == comp) else {
                out.push(format!("{part} приватен, а msg-{comp}.md нет"));
                continue;
            };
            let table = self.variants.get(&comp).cloned().unwrap_or_default();
            let mut code: Option<BTreeSet<String>> = None;
            for (_, file) in self.ctx.model.pepe() {
                if !file.local.ends_with("msg.rs") {
                    continue;
                }
                walk(&file.ast.items, file.test, &mut |item, test| {
                    if let Item::Enum(e) = item
                        && !test
                        && e.ident == format!("{part}Msg")
                    {
                        code = Some(e.variants.iter().map(|v| v.ident.to_string()).collect());
                    }
                });
            }
            let Some(code) = code else {
                out.push(format!("{part} приватен, а enum {part}Msg в msg.rs нет"));
                continue;
            };
            for v in table.difference(&code) {
                out.push(format!(
                    "{}: {part}Msg::{v} есть в таблице, нет в коде",
                    doc.path
                ));
            }
            for v in code.difference(&table) {
                out.push(format!(
                    "{}: {part}Msg::{v} есть в коде, нет в таблице",
                    doc.path
                ));
            }
        }
        self.errors.extend(out);
    }

    /// `TRACE` сценариев против трасс протоколов (К11).
    pub(super) fn scenarios(&mut self) {
        let mut found = Found::default();
        crate::scenarios::check(self.ctx, &mut found);
        // Расхождение под храповиком `RATCHET` (К11, `файл::TRACE_k`) - не ошибка, как в `pepe-arch`.
        let k11: Vec<_> = found.findings.iter().filter(|f| f.k == "К11").collect();
        let ratchet = &self.ctx.frozen.ratchet;
        for f in &k11 {
            let same = k11.iter().filter(|g| g.key == f.key).count();
            let allowed = ratchet.get(&(f.k.to_string(), f.key.clone()));
            if allowed.is_none_or(|a| same > *a) {
                self.errors.push(f.to_string());
            }
        }
    }
}
