//! Вид вкладки "Клавиши" для отрисовки (`KeysView`): поле поиска, сегменты, строки действий
//! с плашками, всплывающая поверхность записи с итогом и кнопками.

use pepe_ui::draw::{
    ChipLook,
    pen::{
        KeyChipView, KeyLine, KeyPopup, KeyRow, KeySearch, KeysView, Verdict as Shown, VerdictTone,
    },
};
use pepe_ui::keys::{Act, Context, Mods};
use pepe_ui::text::{Phrase, Text, t};

use super::tab::{self as keys, ERRORS, Facts, Heard, KeysTab, Line, Typed, Verdict};

/// Где действуют сочетания группы: контексты её действий по порядку, а с общими - "везде".
fn group_contexts(group: pepe_ui::keys::Group) -> String {
    let mut contexts: Vec<Context> = Vec::new();
    let rows =
        (crate::keymap::DEFAULTS.iter()).filter(|row| !row.fixed && row.act.group() == group);
    for &context in rows.flat_map(|row| row.contexts) {
        if !contexts.contains(&context) {
            contexts.push(context);
        }
    }
    if contexts.contains(&Context::Global) {
        return Context::Global.name().to_owned();
    }
    let names: Vec<&str> = contexts.iter().map(|context| context.name()).collect();

    names.join(", ")
}

/// Плашка сочетания для отрисовки.
fn chip(label: String, tip: Option<String>) -> KeyChipView {
    KeyChipView {
        label,
        look: match tip {
            Some(_) => ChipLook::Warned,
            None => ChipLook::Rest,
        },
        tip,
    }
}

impl<F: Typed> KeysTab<F> {
    /// Вид вкладки; `held` - зажатые сейчас модификаторы (для записи).
    pub fn view(&self, facts: Facts, held: Mods) -> KeysView {
        let lines = self.lines(facts);
        let picked = self.picked(&lines);
        let keymap = facts.keymap;
        let changed = keys::changed(keymap);
        let errors = facts.problems.len();
        let mut segments = vec![
            t(Text::AllActs).to_owned(),
            Phrase::ChangedActs(changed).to_string(),
        ];
        if errors > 0 {
            segments.push(Phrase::KeyErrors(errors).to_string());
        }
        let segment = match self.segment() {
            ERRORS if errors == 0 => keys::ALL,
            segment => segment.min(ERRORS),
        };
        let marks = keys::Marks::new(keymap);
        let shown = |line: &Line| match line {
            Line::Group(group) => KeyLine::Group {
                name: group.name().to_owned(),
                context: group_contexts(*group),
            },
            Line::Act(act, letters) => {
                let chips = (marks.chips(*act).into_iter())
                    .map(|(stroke, tip)| chip(stroke.to_string(), tip))
                    .collect();
                let problem = (facts.problems.iter())
                    .find(|(wrong, _)| wrong == act)
                    .map(|(_, problem)| problem.clone());
                KeyLine::Act(KeyRow {
                    name: act.name().to_owned(),
                    letters: letters.clone(),
                    changed: keymap.changed(*act),
                    problem,
                    chips,
                })
            }
        };
        let search = match self.by_press() {
            Some(pressed) => KeySearch::Press(pressed.map(|stroke| stroke.to_string())),
            None => {
                let field = self.field().input();
                KeySearch::Text {
                    text: field.text.to_owned(),
                    caret: self.popup().is_none().then_some(field.caret).flatten(),
                    selection: field.selection,
                }
            }
        };
        let empty = match self.by_press().flatten() {
            Some(stroke) => Phrase::NothingOn(&stroke).to_string(),
            None => t(Text::NothingFound).to_owned(),
        };
        let popup = self.popup().and_then(|popup| {
            let line = lines
                .iter()
                .position(|line| line.act() == Some(popup.act))?;
            Some(self.popup_view(facts, held, line))
        });

        KeysView {
            search,
            by_press: self.by_press().is_some(),
            segment: segment.min(segments.len() - 1),
            segments,
            changed: changed > 0,
            lines: lines.iter().map(shown).collect(),
            picked,
            empty,
            popup,
        }
    }

    /// Поверхность записи у строки `line`.
    fn popup_view(&self, facts: Facts, held: Mods, line: usize) -> KeyPopup {
        let popup = *self.popup().expect("поверхность открыта");
        let keymap = facts.keymap;
        let act = popup.act;
        let mut chips: Vec<KeyChipView> = (keymap.strokes(act).into_iter())
            .map(|stroke| chip(stroke.to_string(), None))
            .collect();
        let verdict = self.verdict(keymap);
        if let Some(record) = popup.record {
            let label = match record.heard {
                Heard::Stroke(stroke) => stroke.to_string(),
                _ if held != Mods::NONE => format!("{held}…"),
                _ => t(Text::Recording).to_owned(),
            };
            let recorded = KeyChipView {
                label,
                look: ChipLook::Record,
                tip: None,
            };
            match chips.get_mut(record.slot) {
                Some(place) => *place = recorded,
                None => chips.push(recorded),
            }
        }
        let (tone, text, note) = match &verdict {
            None => (VerdictTone::Hint, String::new(), String::new()),
            Some(Verdict::Waiting) => (
                VerdictTone::Hint,
                t(Text::Recording).to_owned(),
                t(Text::SystemTakes).to_owned(),
            ),
            Some(Verdict::Unknown) => (
                VerdictTone::Error,
                t(Text::UnknownKey).to_owned(),
                String::new(),
            ),
            Some(Verdict::Same) => (
                VerdictTone::Free,
                t(Text::AlreadySet).to_owned(),
                String::new(),
            ),
            Some(Verdict::Forbidden(why)) => (VerdictTone::Error, why.clone(), String::new()),
            Some(Verdict::Collision(other)) => (
                VerdictTone::Warn,
                Phrase::StrokeOf(&other.name()).to_string(),
                String::new(),
            ),
            Some(Verdict::Overlap(why)) => (VerdictTone::Warn, why.clone(), String::new()),
            Some(Verdict::Free(neighbor)) => (
                VerdictTone::Free,
                t(Text::FreeStroke).to_owned(),
                neighbor.clone().unwrap_or_default(),
            ),
        };
        let main = match &verdict {
            Some(Verdict::Waiting | Verdict::Unknown) => Some((t(Text::Assign), true)),
            Some(Verdict::Free(_) | Verdict::Overlap(_)) => Some((t(Text::Assign), false)),
            Some(Verdict::Collision(_)) => Some((t(Text::Replace), false)),
            Some(Verdict::Forbidden(_)) => Some((t(Text::RecordAgain), false)),
            Some(Verdict::Same) | None => None,
        };

        KeyPopup {
            line,
            chip: popup.chip,
            name: act.name().to_owned(),
            chips,
            focus: popup.record.is_none().then_some(popup.focus),
            verdict: verdict.is_some().then_some(Shown { tone, text, note }),
            buttons: verdict.is_some(),
            main: main.map(|(label, off)| (label.to_owned(), off)),
        }
    }
}

/// Номер места записи для плашки `chip` строки действия `act`: плашка занятого умолчания - новое
/// сочетание.
pub fn slot(keymap: &crate::keymap::Bindings, act: Act, chip: usize) -> usize {
    let now = keymap.strokes(act);
    let shown = keys::Marks::new(keymap).chips(act);

    (shown.get(chip))
        .and_then(|(stroke, _)| now.iter().position(|own| own == stroke))
        .unwrap_or(now.len())
}
