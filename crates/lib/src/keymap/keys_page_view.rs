//! Вид вкладки "Клавиши" для отрисовки (`KeysView`): поле поиска, сегменты, строки действий
//! с плашками, всплывающее окошко записи с итогом и кнопками.

use pepe_ui::draw::{
    ChipState,
    parts::{
        CheckTone, KeyChipView, KeyLineView, KeyRow, KeySearch, KeysView, RecordPopup,
        ShortcutCheckView,
    },
    work_counts::{CountedLayout, count_layout},
};
use pepe_ui::keys::{Context, KeyAction, Mods};
use pepe_ui::text::{Phrase, UiText, t};

use super::keys_page::{
    ALL, ChipData, ERRORS, KeyLine, KeymapInfo, KeysPage, RecordedInput, SearchInput,
    ShortcutCheck, changed_count,
};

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
fn chip(label: String, tooltip: Option<String>) -> KeyChipView {
    KeyChipView {
        label,
        state: match tooltip {
            Some(_) => ChipState::Conflicting,
            None => ChipState::Normal,
        },
        tooltip,
    }
}

impl<F: SearchInput> KeysPage<F> {
    /// Вид вкладки; `held` - зажатые сейчас модификаторы (для записи).
    pub fn view(&self, facts: KeymapInfo, held: Mods) -> KeysView {
        count_layout(CountedLayout::KeysTable);
        let lines = self.lines(facts);
        let selected = self.selected_line(&lines);
        let keymap = facts.keymap;
        let changed = changed_count(keymap);
        let errors = facts.problems.len();
        let mut segments = vec![
            t(UiText::AllActs).to_owned(),
            Phrase::ChangedActs(changed).to_string(),
        ];
        if errors > 0 {
            segments.push(Phrase::KeyErrors(errors).to_string());
        }
        let segment = match self.segment() {
            ERRORS if errors == 0 => ALL,
            segment => segment.min(ERRORS),
        };
        let marks = ChipData::new(keymap);
        let shown = |line: &KeyLine| match line {
            KeyLine::Group(group) => KeyLineView::Group {
                name: group.name().to_owned(),
                context: group_contexts(*group),
            },
            KeyLine::Act(act, letters) => {
                let chips = (marks.chips(*act).into_iter())
                    .map(|(shortcut, tip)| chip(shortcut.to_string(), tip))
                    .collect();
                let problem = (facts.problems.iter())
                    .find(|(wrong, _)| wrong == act)
                    .map(|(_, problem)| problem.clone());
                KeyLineView::Act(KeyRow {
                    name: act.name().to_owned(),
                    letters: letters.clone(),
                    changed: keymap.is_changed(*act),
                    problem,
                    chips,
                })
            }
        };
        let search = match self.by_press() {
            Some(pressed) => KeySearch::Press(pressed.map(|recorded| recorded.to_string())),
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
            Some(shortcut) => Phrase::NothingOn(&shortcut).to_string(),
            None => t(UiText::NothingFound).to_owned(),
        };
        let popup = self.popup().and_then(|popup| {
            let line = lines
                .iter()
                .position(|line| line.act() == Some(popup.act))?;
            Some(self.popup_view(facts, held, line))
        });

        KeysView {
            search,
            searches_by_key_press: self.by_press().is_some(),
            segment: segment.min(segments.len() - 1),
            segments,
            changed: changed > 0,
            lines: lines.iter().map(shown).collect(),
            selected,
            empty,
            popup,
        }
    }

    /// Окошко записи у строки `line`.
    fn popup_view(&self, facts: KeymapInfo, held: Mods, line: usize) -> RecordPopup {
        let popup = *self.popup().expect("поверхность открыта");
        let keymap = facts.keymap;
        let act = popup.act;
        let mut chips: Vec<KeyChipView> = (keymap.shortcuts(act).into_iter())
            .map(|shortcut| chip(shortcut.to_string(), None))
            .collect();
        let verdict = self.verdict(keymap);
        if let Some(record) = popup.record {
            let label = match record.heard {
                RecordedInput::Shortcut(shortcut) => shortcut.to_string(),
                _ if held != Mods::NONE => format!("{held}…"),
                _ => t(UiText::Recording).to_owned(),
            };
            let recorded = KeyChipView {
                label,
                state: ChipState::Recording,
                tooltip: None,
            };
            match chips.get_mut(record.slot) {
                Some(place) => *place = recorded,
                None => chips.push(recorded),
            }
        }
        let (tone, text, note) = match &verdict {
            None => (CheckTone::Hint, String::new(), String::new()),
            Some(ShortcutCheck::Waiting) => (
                CheckTone::Hint,
                t(UiText::Recording).to_owned(),
                t(UiText::SystemTakes).to_owned(),
            ),
            Some(ShortcutCheck::Unknown) => (
                CheckTone::Error,
                t(UiText::UnknownKey).to_owned(),
                String::new(),
            ),
            Some(ShortcutCheck::AlreadyAssigned) => (
                CheckTone::Free,
                t(UiText::AlreadySet).to_owned(),
                String::new(),
            ),
            Some(ShortcutCheck::Forbidden(why)) => (CheckTone::Error, why.clone(), String::new()),
            Some(ShortcutCheck::Collision(other)) => (
                CheckTone::Warn,
                Phrase::ShortcutTakenBy(&other.name()).to_string(),
                String::new(),
            ),
            Some(ShortcutCheck::Overlap(why)) => (CheckTone::Warn, why.clone(), String::new()),
            Some(ShortcutCheck::Free(neighbor)) => (
                CheckTone::Free,
                t(UiText::FreeShortcut).to_owned(),
                neighbor.clone().unwrap_or_default(),
            ),
        };
        let main = match &verdict {
            Some(ShortcutCheck::Waiting | ShortcutCheck::Unknown) => {
                Some((t(UiText::Assign), true))
            }
            Some(ShortcutCheck::Free(_) | ShortcutCheck::Overlap(_)) => {
                Some((t(UiText::Assign), false))
            }
            Some(ShortcutCheck::Collision(_)) => Some((t(UiText::Replace), false)),
            Some(ShortcutCheck::Forbidden(_)) => Some((t(UiText::RecordAgain), false)),
            Some(ShortcutCheck::AlreadyAssigned) | None => None,
        };

        RecordPopup {
            line,
            chip: popup.chip,
            name: act.name().to_owned(),
            chips,
            focus: popup.record.is_none().then_some(popup.focus),
            verdict: verdict
                .is_some()
                .then_some(ShortcutCheckView { tone, text, note }),
            buttons: verdict.is_some(),
            confirm: main.map(|(label, off)| (label.to_owned(), off)),
        }
    }
}

/// Номер места записи для плашки `chip` строки действия `act`: плашка занятого умолчания - новое
/// сочетание.
pub fn slot(keymap: &crate::keymap::Bindings, act: KeyAction, chip: usize) -> usize {
    let now = keymap.shortcuts(act);
    let shown = ChipData::new(keymap).chips(act);

    (shown.get(chip))
        .and_then(|(shortcut, _)| now.iter().position(|own| own == shortcut))
        .unwrap_or(now.len())
}
