//! Собирает вид вкладки "Клавиши" для отрисовки (`KeysView`): поле поиска, сегменты, строки
//! действий с плашками и окошко записи с итогом и кнопками.

use pepe_ui::{
    draw::{
        ChipState,
        parts::{
            CheckTone, KeyChipView, KeyLineView, KeyRow, KeySearch, KeysView, RecordPopup,
            ShortcutCheckView,
        },
        work_counts::{CountedLayout, count_layout},
    },
    keys::{Context, KeyAction, Mods},
    text::{Phrase, UiText, shown, t},
};

use super::keys_page::{
    ALL, ChipData, ERRORS, KeyLine, KeymapInfo, KeysPage, RecordedInput, SearchInput,
    ShortcutCheck, changed_count, taken_defaults,
};

/// Где действуют сочетания группы: контексты её действий через запятую. Если среди них есть общий,
/// указывается только он.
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
    /// Вид вкладки; `held_mods` - модификаторы, зажатые сейчас: их показывает плашка записи.
    pub fn view(&self, info: KeymapInfo, held_mods: Mods) -> KeysView {
        count_layout(CountedLayout::KeysTable);
        let lines = self.lines(info);
        let selected = self.selected_line(&lines);
        let keymap = info.keymap;
        let changed_total = changed_count(keymap);
        let error_count = info.problems.len();
        let mut segments = vec![
            t(UiText::AllActs).to_owned(),
            Phrase::ChangedActs(changed_total).to_string(),
        ];
        if error_count > 0 {
            segments.push(Phrase::KeyErrors(error_count).to_string());
        }
        let segment = match self.segment() {
            ERRORS if error_count == 0 => ALL,
            segment => segment.min(ERRORS),
        };
        let chip_data = ChipData::new(keymap);
        let line_view = |line: &KeyLine| match line {
            KeyLine::Group(group) => KeyLineView::Group {
                name: group.name().to_owned(),
                context: group_contexts(*group),
            },
            KeyLine::Act(action, letters) => {
                let chips = (chip_data.chips(*action).into_iter())
                    .map(|(shortcut, tip)| chip(shortcut.to_string(), tip))
                    .collect();
                let problem = (info.problems.iter())
                    .find(|(failed_action, _)| failed_action == action)
                    .map(|(_, problem)| problem.to_string());
                KeyLineView::Act(KeyRow {
                    name: action.name().to_owned(),
                    letters: letters.clone(),
                    is_changed: keymap.is_changed(*action),
                    problem,
                    chips,
                })
            }
        };
        let search = match self.by_press() {
            Some(pressed_shortcut) => {
                KeySearch::Press(pressed_shortcut.map(|shortcut| shortcut.to_string()))
            }
            None => {
                let field = self.field().input();
                KeySearch::Text {
                    text: field.text.to_owned(),
                    caret: self.popup().is_none().then_some(field.caret).flatten(),
                    selection: field.selection,
                    preedit: field.preedit,
                }
            }
        };
        let empty = match self.by_press().flatten() {
            Some(shortcut) => Phrase::NothingOn(shown(shortcut)).to_string(),
            None => t(UiText::NothingFound).to_owned(),
        };
        let popup = self.popup().and_then(|popup| {
            let line = lines
                .iter()
                .position(|line| line.act() == Some(popup.act))?;
            Some(self.popup_view(*popup, info, (held_mods, line)))
        });

        KeysView {
            search,
            searches_by_key_press: self.by_press().is_some(),
            segment: segment.min(segments.len() - 1),
            segments,
            can_reset: changed_total > 0 || error_count > 0,
            lines: lines.iter().map(line_view).collect(),
            selected,
            empty,
            popup,
        }
    }

    /// Вид окошка записи у строки `line`.
    fn popup_view(
        &self,
        popup: super::keys_page::RecordPopupState,
        info: KeymapInfo,
        (held_mods, line): (Mods, usize),
    ) -> RecordPopup {
        let keymap = info.keymap;
        let action = popup.act;
        let mut chips: Vec<KeyChipView> = (keymap.shortcuts(action).into_iter())
            .map(|shortcut| chip(shortcut.to_string(), None))
            .collect();
        let verdict = self.verdict(keymap);
        if let Some(record) = popup.record {
            let label = match record.input {
                RecordedInput::Shortcut(_) if record.reset => {
                    let shortcuts = taken_defaults(keymap, action);
                    let labels: Vec<String> = shortcuts.iter().map(ToString::to_string).collect();

                    labels.join(", ")
                }
                RecordedInput::Shortcut(shortcut) => shortcut.to_string(),
                _ if held_mods != Mods::NONE => format!("{held_mods}…"),
                _ => t(UiText::Recording).to_owned(),
            };
            let recorded_chip = KeyChipView {
                label,
                state: ChipState::Recording,
                tooltip: None,
            };
            match chips.get_mut(record.slot) {
                Some(chip_view) => *chip_view = recorded_chip,
                None => chips.push(recorded_chip),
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
            Some(ShortcutCheck::Forbidden(reason)) => {
                (CheckTone::Error, reason.clone(), String::new())
            }
            Some(ShortcutCheck::Collision(conflicting_actions)) => (
                CheckTone::Warn,
                Phrase::ShortcutTakenBy(conflicting_actions.as_slice().into()).to_string(),
                String::new(),
            ),
            Some(ShortcutCheck::Overlap(reason)) => {
                (CheckTone::Warn, reason.clone(), String::new())
            }
            Some(ShortcutCheck::Free(neighbor)) => (
                CheckTone::Free,
                t(UiText::FreeShortcut).to_owned(),
                neighbor.clone().unwrap_or_default(),
            ),
        };
        let confirm_button = match &verdict {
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
            name: action.name().to_owned(),
            chips,
            focus: popup.record.is_none().then_some(popup.focus),
            verdict: verdict
                .is_some()
                .then_some(ShortcutCheckView { tone, text, note }),
            buttons: verdict.is_some(),
            confirm: confirm_button.map(|(label, is_disabled)| (label.to_owned(), is_disabled)),
        }
    }
}

/// Какое по счёту сочетание действия `action` записывать при щелчке по плашке `chip`. У плашки
/// сочетания, отданного другому действию, записывается новое.
pub fn slot(keymap: &crate::keymap::Bindings, action: KeyAction, chip: usize) -> usize {
    let shortcuts = keymap.shortcuts(action);
    let chips = ChipData::new(keymap).chips(action);

    (chips.get(chip))
        .and_then(|(shortcut, _)| shortcuts.iter().position(|assigned| assigned == shortcut))
        .unwrap_or(shortcuts.len())
}
