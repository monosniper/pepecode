//! Заморозка 3.11 сама по себе, устаревшие имена, варианты таблиц `msg-*.md` и их упоминания.

use std::collections::BTreeSet;

use super::{Doc, FORBIDDEN, Protocols, STD, capitalize, comp_of, re, strip_instead, top_names};

impl Protocols<'_> {
    /// 3.11: у каждого факта владелец; типы полей - из заморозки, непрозрачных, `std`.
    pub(super) fn frozen_types(&mut self) {
        for v in self.f.names("Fact") {
            if self.f.fact_owner(&v).is_none() {
                self.err(format!(
                    "frozen.rs 3.11: у факта {v} нет владельца (строка \"Факты <владелец>\")"
                ));
            }
        }
        let k13_except = self.set("Исключения К13");
        let types: Vec<(String, Vec<String>)> = self
            .f
            .types
            .iter()
            .map(|(n, s)| (n.clone(), s.field_types()))
            .collect();
        for (tname, texts) in types {
            for t in texts {
                let mut names: BTreeSet<String> = re(r"\b([A-Z]\w*)\b")
                    .captures_iter(&t)
                    .map(|c| c[1].to_string())
                    .collect();
                if re(r"\bdyn\b").is_match(&t) {
                    names.insert("dyn".into());
                }
                if re(r"\bimpl\b").is_match(&t) {
                    names.insert("impl".into());
                }
                for n in names {
                    if FORBIDDEN.contains(&n.as_str()) {
                        if !k13_except.contains(&tname) {
                            self.err(format!("К13 (3.11): в {tname} запрещённое {n}"));
                        }
                    } else if !self.f.types.contains_key(&n)
                        && !self.f.opaque.contains_key(&n)
                        && !STD.contains(&n.as_str())
                        && !self.parts.contains(&n)
                        && n.chars().count() > 1
                    {
                        self.err(format!("К12 (3.11): тип {n} в {tname} не заморожен (types, непрозрачные или std)"));
                    }
                }
            }
        }
    }

    /// 9. Устаревшие имена (решения ревью 2 и 3).
    pub(super) fn stale(&mut self) {
        let list: &[(&str, &str)] = &[
            (
                r"\bTabsMsg::|\bto\(\w+, Tabs, |\bto\(Tabs, |\bfact\(Tabs, |\bReset\(Tabs\)",
                "Tabs разделён на Texts и Panes (Б6)",
            ),
            (
                r"\b(Menu|Modal)Msg::|\bto\(\w+, (Menu|Modal), |\bto\((Menu|Modal), ",
                "Menu и Modal - служба Popup (C25)",
            ),
            (
                r"\bAnswer::Act\b|Answered\(t, Act|Rows::Acts|\bRows = ",
                "меню действий - PopupMsg::Offer, выбор - KeymapMsg::Act (Б1)",
            ),
            (
                r"\bKeymapMsg::Answered\b|\bMouseMsg::Answered\b",
                "компоненты ввода не спрашивают (Б1, Н1)",
            ),
            (
                r"asker: Option<|asker: None\b|asker: (?:Keymap|Mouse)\b/?",
                "Asker - только свой, по билету (Б1)",
            ),
            (
                r"\bStampRead\b",
                "отметка до чтения едет в TextsMsg::Loaded (Б2)",
            ),
            (
                r"ViewersMsg::<",
                "вид не текста Viewers читает сам на Opened (Б2)",
            ),
            (
                r"\bSessionPart\b",
                "часть сеанса - Part(Vec<u8>) в ответе своего владельца (Б1)",
            ),
            (
                r"Dismissed \{ replaced",
                "замену дополнения решает спрашивающий (Б5)",
            ),
            (r"\bForgetRows\b", "PaintOp::ForgetRows отменён (И20)"),
            (
                r"\bMouseMsg::(?:Left|Modifiers)\b",
                "Mouse слушает факты PointerLeft/Modifiers (Н1)",
            ),
            (
                r"\bFilesMsg::(?:Blur|Focus)\b",
                "куда идут клавиши - PanesMsg::Focus (C2)",
            ),
            (
                r"\bbar_held\b",
                "Geometry.bar_held убран: захват полосы Texts знает из Thumb (Н4)",
            ),
            (r"\bEffect::Launch\b", "WindowOp::Launch"),
            (
                r"reply\(Поток, ",
                "поток отвечает только породившему: reply(X, \"V\") (Б2)",
            ),
        ];
        let mut out = Vec::new();
        for doc in self.docs() {
            let t = strip_instead(&doc.text);
            let doc = Doc {
                path: doc.path.clone(),
                text: t,
            };
            for (pattern, why) in list {
                for m in re(pattern).find_iter(&doc.text) {
                    if m.as_str().ends_with('/') {
                        continue;
                    }
                    out.push(format!(
                        "{}: устаревшее `{}`: {why}",
                        doc.at(m.start()),
                        m.as_str().trim()
                    ));
                }
            }
        }
        self.errors.extend(out);
    }

    /// 1. Сообщения: варианты таблиц `msg-*.md`, упоминания `<X>Msg::V` и трассы.
    pub(super) fn messages(&mut self) {
        let input = self.set("Ввод");
        // Ввод и службы не спрашивают: ответов им не бывает.
        let services = self.set("Службы");
        let row = re(r"(?m)^\|([^|\n]+)\|([^|\n]*)\|([^|\n]*)\|");
        let tick = re(r"`(\w+)`");
        for doc in &self.msgs {
            let comp = comp_of(&doc.path);
            let cap = capitalize(&comp);
            let mut vs = BTreeSet::new();
            if !(input.contains(&cap)
                || services.contains(&cap)
                || comp == "keymap"
                || comp == "mouse")
            {
                vs.insert("Answered".to_string());
            }
            let text = doc.text.replace("\\|", "/");
            for r in row.captures_iter(&text) {
                let names: BTreeSet<String> = tick
                    .captures_iter(&r[1])
                    .map(|c| c[1].to_string())
                    .collect();
                if names.is_empty() || ["Вариант", "---"].contains(&r[1].trim()) {
                    continue;
                }
                for n in &names {
                    self.senders_col
                        .entry(comp.clone())
                        .or_default()
                        .insert(n.clone(), r[3].to_string());
                    if re(r"\basker\b").is_match(&r[2]) {
                        self.asker_variants
                            .entry(comp.clone())
                            .or_default()
                            .insert(n.clone());
                    }
                }
                vs.extend(names);
            }
            self.variants.insert(comp, vs);
        }
        let mention = re(r"\b([A-Z]\w*)Msg::(\{|\w+)");
        let mut out = Vec::new();
        for doc in self.docs() {
            let t = &doc.text;
            for c in mention.captures_iter(t) {
                let comp = c[1].to_string();
                if ["Tabs", "Menu", "Modal"].contains(&comp.as_str()) {
                    continue;
                }
                let start = c.get(0).map_or(0, |m| m.start());
                let names: Vec<String> = if &c[2] == "{" {
                    let open = c.get(2).map_or(0, |m| m.start());
                    let mut depth = 0;
                    let mut end = t.len();
                    for (i, ch) in t[open..].char_indices() {
                        depth += match ch {
                            '{' => 1,
                            '}' => -1,
                            _ => 0,
                        };
                        if depth == 0 {
                            end = open + i;
                            break;
                        }
                    }
                    top_names(&t[open + 1..end]).into_iter().collect()
                } else {
                    vec![c[2].to_string()]
                };
                let lower = comp.to_lowercase();
                let Some(vs) = self.variants.get(&lower) else {
                    out.push(format!(
                        "{}: нет компонента {comp} (msg-{lower}.md)",
                        doc.at(start)
                    ));
                    continue;
                };
                for v in names {
                    if !vs.contains(&v) {
                        out.push(format!(
                            "{}: {comp}Msg::{v} нет в msg-{lower}.md",
                            doc.at(start)
                        ));
                    }
                }
            }
        }
        let trace = re(r#"\bto\((\w+), (\w+), "(\w+)"\)|\breply\((\w+), "(\w+)"\)"#);
        for doc in &self.protos {
            for c in trace.captures_iter(&doc.text) {
                let (comp, v) = match c.get(2) {
                    Some(to) => (to.as_str(), &c[3]),
                    None => (&c[4], &c[5]),
                };
                let lower = comp.to_lowercase();
                if let Some(vs) = self.variants.get(&lower)
                    && !vs.contains(v)
                {
                    out.push(format!(
                        "{}: трасса {comp}Msg::{v} нет в msg-{lower}.md",
                        doc.at(c.get(0).map_or(0, |m| m.start()))
                    ));
                }
            }
        }
        self.errors.extend(out);
    }
}
