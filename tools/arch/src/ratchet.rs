//! К18: храповики. Нарушения сверх храповика (`RATCHET`: критерий, ключ, число) - ошибки своего
//! критерия; меньше храповика и числа `COUNTS`, отличные от нынешних, - ошибки К18.

use std::collections::BTreeMap;

use crate::{Ctx, Finding, Found, Report};

pub fn settle(ctx: &Ctx, found: Found) -> Report {
    let mut errors = Vec::new();
    let frozen_rs = "tools/arch/src/frozen.rs";
    let mut groups: BTreeMap<(String, String), Vec<Finding>> = BTreeMap::new();
    for f in found.findings {
        if f.k == "К18" {
            errors.push(f);
        } else {
            groups
                .entry((f.k.to_string(), f.key.clone()))
                .or_default()
                .push(f);
        }
    }
    let mut table = String::from("const RATCHET: &[(&str, &str, usize)] = &[\n");
    let mut ratchets = 0;
    for ((k, key), list) in &groups {
        table.push_str(&format!("    ({k:?}, {key:?}, {}),\n", list.len()));
        let allowed = ctx
            .frozen
            .ratchet
            .get(&(k.clone(), key.clone()))
            .copied()
            .unwrap_or(0);
        if allowed > 0 {
            ratchets += 1;
        }
        if list.len() > allowed {
            for f in list {
                let mut f = f.clone();
                if allowed > 0 {
                    f.text = format!("{} (храповик `{key}`: {} > {allowed})", f.text, list.len());
                }
                errors.push(f);
            }
        } else if list.len() < allowed {
            let text = format!(
                "{k} `{key}`: {} < храповика {allowed} - сократи RATCHET",
                list.len()
            );
            errors.push(Finding::new("К18", frozen_rs, 0, text));
        }
    }
    table.push_str("];\n");
    for ((k, key), allowed) in &ctx.frozen.ratchet {
        if !groups.contains_key(&(k.clone(), key.clone())) {
            let text = format!("{k} `{key}`: 0 < храповика {allowed} - убери из RATCHET");
            errors.push(Finding::new("К18", frozen_rs, 0, text));
        }
    }
    let mut counts = String::from("const COUNTS: &[(&str, usize)] = &[\n");
    for c in &found.counts {
        counts.push_str(&format!("    ({:?}, {}),\n", c.name, c.value));
        let Some(&want) = ctx.frozen.counts.get(c.name) else {
            continue;
        };
        use std::cmp::Ordering::{Greater, Less};
        let (k, text) = match (c.value.cmp(&want), c.up) {
            (Greater, false) => (c.name, format!("{} > храповика {want}", c.value)),
            (Less, true) => (c.name, format!("{} < храповика {want} - откат", c.value)),
            (Less, false) => (
                "К18",
                format!(
                    "{}: {} < храповика {want} - сократи COUNTS",
                    c.name, c.value
                ),
            ),
            (Greater, true) => (
                "К18",
                format!(
                    "{}: {} > храповика {want} - подними COUNTS",
                    c.name, c.value
                ),
            ),
            _ => continue,
        };
        let k = crate::KS
            .iter()
            .find(|x| **x == k.split(' ').next().unwrap_or(k).trim_end_matches('с'))
            .copied()
            .unwrap_or("К18");
        let file = if k == "К18" {
            frozen_rs
        } else {
            "crates/pepe/src"
        };
        errors.push(Finding::new(k, file, 0, text));
    }
    counts.push_str("];\n");
    let mut rows = found.rows;
    let mut seen = std::collections::BTreeSet::new();
    for row in &mut rows {
        if !seen.insert(row.k) {
            continue;
        }
        if let Some(n) = ctx.frozen.counts.get(row.k) {
            row.limit = format!("{}; храповик {n}", row.limit);
        }
    }
    rows.push(crate::Row {
        k: "К18",
        value: format!(
            "храповиков нарушений {ratchets}, чисел {}",
            ctx.frozen.counts.len()
        ),
        limit: "только вниз".into(),
    });
    errors
        .sort_by(|a, b| (a.k.len(), a.k, &a.file, a.line).cmp(&(b.k.len(), b.k, &b.file, b.line)));
    Report {
        rows,
        errors,
        matrix: found.matrix,
        ratchets: format!("{counts}\n{table}"),
    }
}
