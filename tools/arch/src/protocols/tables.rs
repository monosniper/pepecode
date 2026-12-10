//! Таблицы `msg-*.md`: листья К19, виды ответов, заморозка вглубь, билеты, трассы, `Resynced`.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Doc, Protocols, code_enums, comp_of, enum_fields, field_spec, payload, re, split_py,
    strip_instead, struct_fields,
};
use crate::scenarios::{parse, rules};

impl Protocols<'_> {
    /// К19: листья входа (вложенные перечисления-команды раскрыты, ответы - по видам).
    pub(super) fn leaves(&mut self) {
        let leaf_limit = self.f.number("Листьев входа");
        let code = code_enums(self.ctx.model);
        let mut doc_enums: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let spec_re = re(r"`(\w+) = ([^`]+)`");
        for doc in &self.msgs {
            for line in doc.text.lines().filter(|l| !l.starts_with('|')) {
                for c in spec_re.captures_iter(line) {
                    let alts = split_py(&c[2].replace("\\|", "|"), '|')
                        .into_iter()
                        .filter(|x| !x.is_empty())
                        .collect();
                    doc_enums.insert(c[1].to_string(), alts);
                }
            }
        }
        let mut shared: BTreeSet<String> = self.f.types.keys().cloned().collect();
        shared.extend(self.f.opaque.keys().cloned());
        let mut enum_tables: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let row2 = re(r"(?m)^\|([^|\n]+)\|((?:\\\||[^|\n])*)\|");
        let names_re = re(r"\b([A-Z]\w*)\b");
        for doc in &self.msgs {
            let comp = comp_of(&doc.path);
            for r in row2.captures_iter(&doc.text) {
                for n in names_re.captures_iter(&field_spec(&r[2])) {
                    enum_tables
                        .entry(n[1].to_string())
                        .or_default()
                        .insert(comp.clone());
                }
            }
        }
        let alts_of = |name: &str| doc_enums.get(name).or_else(|| code.get(name)).cloned();
        let sole_re = re(r"^(?:Option<|Result<|Vec<)?(\w+)(?:>|, [^>]*>)?$");
        let leaves_of = |spec: &str, comp: &str| -> usize {
            let mut total = 1;
            let top = split_py(spec, ',');
            for f in top.iter().filter(|x| x.contains('|')) {
                let head = f.split('|').next().unwrap_or("");
                let body = if head.contains(':') {
                    f.split_once(':').map_or(f.as_str(), |(_, b)| b)
                } else {
                    f.as_str()
                };
                let alts: Vec<String> = split_py(body, '|')
                    .into_iter()
                    .filter(|x| !x.is_empty())
                    .collect();
                let kinds: BTreeSet<String> = alts.iter().map(|a| payload(a)).collect();
                if kinds.len() > 1 || top.len() == 1 {
                    total += alts.len().saturating_sub(1);
                }
            }
            let sole = sole_re.captures(spec.trim()).map(|c| c[1].to_string());
            let names: BTreeSet<String> = names_re
                .captures_iter(spec)
                .map(|c| c[1].to_string())
                .collect();
            for n in names {
                let Some(alts) = alts_of(&n) else {
                    continue;
                };
                let only_here = enum_tables
                    .get(&n)
                    .is_none_or(|s| s.len() == 1 && s.contains(comp));
                if shared.contains(&n) || self.parts.contains(&n) || !only_here {
                    continue;
                }
                let kinds: BTreeSet<String> = alts.iter().map(|a| payload(a)).collect();
                if sole.as_deref() == Some(n.as_str()) || kinds.len() > 1 {
                    total += alts.len().saturating_sub(1);
                }
            }
            total
        };
        let row3 = re(r"(?m)^\|([^|\n]+)\|((?:\\\||[^|\n])*)\|([^|\n]*)\|");
        let tick = re(r"`(\w+)`");
        let mut out = Vec::new();
        let mut verbose = Vec::new();
        for doc in &self.msgs {
            let comp = comp_of(&doc.path);
            let (mut count, mut detail) = (0, Vec::new());
            for r in row3.captures_iter(&doc.text) {
                let names: Vec<String> = tick
                    .captures_iter(&r[1])
                    .map(|c| c[1].to_string())
                    .collect();
                if names.is_empty() || ["Вариант", "---"].contains(&r[1].trim()) {
                    continue;
                }
                for n in &names {
                    let k = if n == "Answered" {
                        let both = format!("{}{}", &r[2], &r[3]);
                        let got: BTreeSet<String> = tick
                            .captures_iter(&both)
                            .map(|c| c[1].to_string())
                            .filter(|v| self.answer_variants.contains_key(v))
                            .collect();
                        if got.is_empty() {
                            out.push(format!(
                                "{}: Answered - перечисли принимаемые ответы (листья К19, 3.4)",
                                doc.path
                            ));
                        }
                        got.len().max(1)
                    } else if names.len() == 1 {
                        leaves_of(&field_spec(&r[2]), &comp)
                    } else {
                        1
                    };
                    count += k;
                    if k > 1 {
                        detail.push(format!("{n}={k}"));
                    }
                }
            }
            if count > leaf_limit {
                out.push(format!(
                    "К19: у {comp} листьев входа {count} > {leaf_limit} ({})",
                    detail.join(", ")
                ));
            }
            verbose.push((
                count,
                format!("К19 {comp}: {count} ({})", detail.join(", ")),
            ));
        }
        verbose.sort_by_key(|v| std::cmp::Reverse(v.0));
        self.verbose.extend(verbose.into_iter().map(|(_, t)| t));
        self.errors.extend(out);
    }

    /// 12. Виды ответов есть среди ответов; сообщения с билетом - от спрашивающих.
    pub(super) fn answer_kinds(&mut self) {
        for kind in ["Промежуточные", "Любые"] {
            for v in self.f.names(kind) {
                if !self.answer_variants.contains_key(&v) {
                    self.err(format!("frozen.rs 3.11: {kind}: {v} - нет такого ответа"));
                }
            }
        }
        let row = re(r"(?m)^\|([^|\n]+)\|([^|\n]*)\|([^|\n]*)\|");
        let mut out = Vec::new();
        for (comp, cols) in &self.senders_col {
            let mut askers = BTreeSet::new();
            for v in self.asker_variants.get(comp).into_iter().flatten() {
                askers.extend(
                    super::words(&cols[v])
                        .into_iter()
                        .filter(|w| self.parts.contains(w)),
                );
            }
            for doc in self
                .msgs
                .iter()
                .filter(|d| d.path.ends_with(&format!("msg-{comp}.md")))
            {
                for r in row.captures_iter(&doc.text) {
                    let spec = field_spec(&r[2]);
                    if re(r"\bTicket\b").is_match(&spec)
                        && !re(r"\basker\b").is_match(&spec)
                        && !r[1].contains("Answered")
                    {
                        let bad: Vec<String> = super::words(&r[3])
                            .into_iter()
                            .filter(|w| self.parts.contains(w) && !askers.contains(w))
                            .collect();
                        if !bad.is_empty() {
                            out.push(format!(
                                "{}: {} с билетом шлёт {bad:?}, а он не спрашивает {comp} (3.4)",
                                doc.path,
                                r[1].trim()
                            ));
                        }
                    }
                }
            }
        }
        self.errors.extend(out);
    }

    /// 4. Заморозка вглубь: упоминания вариантов и полей в протоколах.
    pub(super) fn deep(&mut self) {
        let checks: &[(&str, &str)] = &[
            (r"([\w.])?Fact::(\w+)", "Fact"),
            (r#"\bfact\(\w+, "(\w+)"\)"#, "Fact"),
            (r"\bCx\.(\w+)", "Cx"),
            (r"\bCx\.geometry\.(\w+)", "Geometry"),
            (r"\bCx\.measure\.(\w+)", "Measure"),
            (r"\bPaintOp::(\w+)", "PaintOp"),
            (r"\bEffect::Paint\((?:PaintOp::)?(\w+)", "PaintOp"),
            (r"\bWindowOp::(\w+)", "WindowOp"),
            (r"\bEffect::Window\((?:WindowOp::)?(\w+)", "WindowOp"),
            (r"(\w)?Effect::(\w+)", "Effect"),
            (r"\bLayer::(\w+)", "Layer"),
            (r"сло(?:й|я|ем|ев|и|ю|ях|е)\s+`(\w+)`", "Layer"),
        ];
        let mut out = Vec::new();
        let fields_re = re(
            r"\b(Fact|Answer|WindowOp|PaintOp|(?:[A-Z]\w*Answer)|(?:[A-Z]\w+))(?:::(\w+))? \{([^{}`|]*)\}",
        );
        let answer_re = re(r"(\w)?Answer::(\w+)");
        let dot_re = re(
            r"\b(Doc|Caret|Cx|Geometry|Split|Screen|DiskEventBatch|Placement|SettingsDiff|TextsState)\.(\w+)",
        );
        for doc in self.docs() {
            let doc = Doc {
                path: doc.path.clone(),
                text: strip_instead(&doc.text),
            };
            let t = &doc.text;
            for (pattern, kind) in checks {
                let allowed: BTreeSet<String> = self.f.names(kind).into_iter().collect();
                for c in re(pattern).captures_iter(t) {
                    // Вместо обратного просмотра: группа 1 - символ перед `Fact::`/`Effect::`.
                    let (before, name) = if c.len() == 3 {
                        (c.get(1), &c[2])
                    } else {
                        (None, &c[1])
                    };
                    if before.is_some() {
                        continue;
                    }
                    if !allowed.contains(name) {
                        out.push(format!(
                            "{}: {kind} {name} не в заморозке 3.11",
                            doc.at(c.get(0).map_or(0, |m| m.start()))
                        ));
                    }
                }
            }
            for c in fields_re.captures_iter(t) {
                let kind = &c[1];
                let v = c.get(2).map(|m| m.as_str());
                let body = &c[3];
                let names: BTreeSet<String> = body
                    .split(',')
                    .filter_map(super::first_word)
                    .filter(|n| n != "..")
                    .collect();
                let at = doc.at(c.get(0).map_or(0, |m| m.start()));
                if kind == "Answer"
                    && let Some(v) = v
                {
                    match self.answer_variants.get(v) {
                        None => {
                            if !self.responders.contains_key(v) && v != "Server" {
                                out.push(format!(
                                    "{at}: Answer::{v} нет ни у одного отвечающего (3.11)"
                                ));
                            }
                        }
                        Some(cands) => {
                            if !cands
                                .iter()
                                .any(|(_, f)| f.as_ref().is_some_and(|f| names.is_subset(f)))
                            {
                                out.push(format!(
                                    "{at}: поля Answer::{v} {{{}}} не по заморозке",
                                    sorted(&names)
                                ));
                            }
                        }
                    }
                } else if let (Some(variants), Some(v)) = (enum_fields(self.f, kind), v) {
                    if let Some(fields) = variants.get(v) {
                        let mut fields = fields.clone();
                        if fields.is_none() {
                            let raw = self.f.raw.get(kind).cloned().unwrap_or_default();
                            if let Some(inner) = re(&format!(r"{v}\((\w+)\)")).captures(&raw) {
                                fields = struct_fields(self.f, &inner[1]);
                            }
                        }
                        if fields.is_none_or(|f| !names.is_subset(&f)) {
                            out.push(format!(
                                "{at}: поля {kind}::{v} {{{}}} не по заморозке",
                                sorted(&names)
                            ));
                        }
                    }
                } else if v.is_none()
                    && let Some(fields) = struct_fields(self.f, kind)
                    && !names.is_subset(&fields)
                {
                    let extra: BTreeSet<String> = names.difference(&fields).cloned().collect();
                    out.push(format!(
                        "{at}: поля {kind} {{{}}} нет в заморозке",
                        sorted(&extra)
                    ));
                }
            }
            for c in answer_re.captures_iter(t) {
                let v = &c[2];
                if c.get(1).is_none()
                    && !self.answer_variants.contains_key(v)
                    && !self.responders.contains_key(v)
                    && v != "Server"
                {
                    out.push(format!(
                        "{}: Answer::{v} нет ни у одного отвечающего (3.11)",
                        doc.at(c.get(0).map_or(0, |m| m.start()))
                    ));
                }
            }
            for c in dot_re.captures_iter(t) {
                if let Some(fields) = struct_fields(self.f, &c[1])
                    && !fields.contains(&c[2])
                {
                    out.push(format!(
                        "{}: поля {}.{} нет в заморозке",
                        doc.at(c.get(0).map_or(0, |m| m.start())),
                        &c[1],
                        &c[2]
                    ));
                }
            }
        }
        self.errors.extend(out);
    }

    /// 5. Билеты: `Asker<X>` - в `msg-x.md` или в описании `XMsg`; `Answered` - от спрошенных.
    pub(super) fn tickets(&mut self) {
        let mut out = Vec::new();
        let asker = re(r"\bAsker<(\w+)>");
        for doc in self.docs() {
            let own = doc.path.contains("msg-").then(|| comp_of(&doc.path));
            for c in asker.captures_iter(&doc.text) {
                let x = &c[1];
                let start = c.get(0).map_or(0, |m| m.start());
                let line_start = doc.text[..start].rfind('\n').map_or(0, |i| i + 1);
                let line = &doc.text[line_start..start];
                if let Some(own) = &own
                    && x.to_lowercase() != *own
                    && !line.contains(&format!("{x}Msg::"))
                {
                    out.push(format!(
                        "{}: Asker<{x}> вне msg-{}.md и не в описании {x}Msg",
                        doc.at(start),
                        x.to_lowercase()
                    ));
                }
                if !self.parts.contains(x) {
                    out.push(format!(
                        "{}: Asker<{x}> - нет компонента {x}",
                        doc.at(start)
                    ));
                }
            }
        }
        let file_of: BTreeMap<String, String> = self
            .parts
            .iter()
            .map(|p| (p.to_lowercase(), p.clone()))
            .collect();
        let me_of = |comp: &str| {
            file_of
                .get(comp)
                .cloned()
                .unwrap_or_else(|| super::capitalize(comp))
        };
        let mut ask_edges = BTreeSet::new();
        for (comp, vs) in &self.asker_variants {
            for v in vs {
                for w in super::words(&self.senders_col[comp][v]) {
                    if self.parts.contains(&w) {
                        ask_edges.insert((w, me_of(comp)));
                    }
                }
            }
        }
        for (comp, cols) in &self.senders_col {
            let Some(col) = cols.get("Answered") else {
                continue;
            };
            let me = me_of(comp);
            for y in super::words(col) {
                if self.parts.contains(&y) && !ask_edges.contains(&(me.clone(), y.clone())) {
                    out.push(format!(
                        "msg-{comp}.md: Answered от {y}, но {me} не спрашивает {y} (нет варианта с asker в msg-{}.md, где {me} среди \"Кто шлёт\")",
                        y.to_lowercase()
                    ));
                }
            }
        }
        self.errors.extend(out);
    }

    /// 7, 13. Трассы: вложенный список 3.12, правила дерева, обстановка в заголовке.
    pub(super) fn traces(&mut self) {
        let mut out = Vec::new();
        let services: BTreeSet<String> = self.f.names("Службы").into_iter().collect();
        let owner = |v: &str| self.f.fact_owner(v);
        for doc in &self.protos {
            let lines: Vec<&str> = doc.text.lines().collect();
            for (i, head) in lines.iter().enumerate() {
                if !head.starts_with("Трасса") {
                    continue;
                }
                if ["`to(", "`fact(", "`spawn(", "`reply("]
                    .iter()
                    .any(|x| head.contains(x))
                {
                    out.push(format!(
                        "{}:{}: старый формат трассы (одной строкой) - вложенный список 3.12",
                        doc.path,
                        i + 1
                    ));
                    continue;
                }
                if !head
                    .split_once('(')
                    .is_some_and(|(_, rest)| rest.contains(';'))
                {
                    let short: String = head.chars().take(60).collect();
                    out.push(format!("{}: трасса без обстановки (`Трасса (<что делаем>; <обстановка>)`, 3.12): {short}", doc.path));
                }
                let body: Vec<&str> = lines[i + 1..]
                    .iter()
                    .take_while(|l| l.trim_start().starts_with("- "))
                    .copied()
                    .collect();
                if body.is_empty() {
                    out.push(format!("{}:{}: трасса пуста", doc.path, i + 1));
                    continue;
                }
                let (nodes, errors) = parse(&body.join("\n"));
                for (j, e) in errors {
                    out.push(format!("{}:{}: {e}", doc.path, i + 2 + j));
                }
                for (j, e) in rules(&nodes, &owner) {
                    out.push(format!("{}:{}: {e}", doc.path, i + 2 + j));
                }
                for (j, n) in nodes.iter().enumerate() {
                    if n.kind == "deadline" && !self.parts.contains(&n.args[0]) {
                        out.push(format!(
                            "{}:{}: deadline({}) - нет компонента",
                            doc.path,
                            i + 2 + j,
                            n.args[0]
                        ));
                    }
                    if n.kind == "legacy" {
                        out.push(format!(
                            "{}: legacy( в протоколе - мосты только в сценариях (3.12)",
                            doc.path
                        ));
                    }
                    if n.kind == "fact" && services.contains(&n.args[0]) {
                        out.push(format!("{}: служба {} пишет факт", doc.path, n.args[0]));
                    }
                }
            }
        }
        self.errors.extend(out);
    }

    /// 8. Держатель копий текстов (слушает `Opened`/`Edited`/`Closed`) слушает `Resynced`.
    pub(super) fn resynced(&mut self) {
        let listen_re = re(r"(?:Принимает|Слушает|Получает факты|Факты, которые слушает)[^\n]*");
        let copies = re(r"`(?:Opened|Edited|Closed)`");
        let mut out = Vec::new();
        for doc in &self.msgs {
            let listen: Vec<&str> = listen_re.find_iter(&doc.text).map(|m| m.as_str()).collect();
            let listen = listen.join(" ");
            if copies.is_match(&listen) && !listen.contains("Resynced") {
                out.push(format!("{}: держит копии текстов (Opened/Edited/Closed), но не слушает Resynced (3.10)", doc.path));
            }
        }
        self.errors.extend(out);
    }
}

fn sorted(names: &BTreeSet<String>) -> String {
    names.iter().cloned().collect::<Vec<_>>().join(", ")
}
