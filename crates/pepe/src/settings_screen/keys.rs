//! Вкладка "Клавиши": нажатия (запись, поиск по нажатию, окошко записи, список и поле
//! поиска), щелчки по её местам, вставка в поле. Итог - строки `key.*` в `Config`, сброс всех -
//! окошком `Popup`.

use pepe_lib::keymap::{
    Bindings,
    keys_page::{self, ENTER, ESC, KeyLine, KeymapInfo, RecordedInput, SearchInput, Values},
    keys_page_view::slot,
};
use pepe_ui::{
    draw::parts::{KeySpot, KeysView},
    keys::{KeyAction, KeyName, Mods, Shortcut},
    text::{Phrase, UiText, t},
};

use super::msg::SettingsScreenMsg;
use super::{
    OpenScreen, ScreenInputs, SettingsScreen,
    rows::{KEYS, SECTIONS},
};
use crate::{
    config::msg::ConfigMsg,
    exec::{Cx, Reply, work::RequestSlot},
    popup::{
        Popup,
        msg::{DialogWidth, PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    status::msg::StatusMsg,
    system::ClipboardRead,
    widget::field::{self, Field, FieldOutcome},
};

/// Окошко сброса всех сочетаний.
const RESET: RequestSlot = RequestSlot::new("reset keys");
/// Кнопка "Сбросить" окошка.
const RESET_KEYS: usize = 0;

/// Что берёт поле поиска вкладки: поле, строки и страницы списка, Enter, Esc, Tab.
pub(super) const ACTS: &[KeyAction] = &{
    let mut acts = [KeyAction::CommonCancel; field::ACTS.len() + 8];
    let mut at = 0;
    while at < field::ACTS.len() {
        acts[at] = field::ACTS[at];
        at += 1;
    }
    let more = [
        KeyAction::ListUp,
        KeyAction::ListDown,
        KeyAction::ListPageUp,
        KeyAction::ListPageDown,
        KeyAction::ListAccept,
        KeyAction::CommonCancel,
        KeyAction::FocusNext,
        KeyAction::FocusPrev,
    ];
    let mut next = 0;
    while next < more.len() {
        acts[at + next] = more[next];
        next += 1;
    }

    acts
};

/// Что берёт поле узла GitLab: поле, Enter и Esc.
pub(super) const GITLAB_ACTS: &[KeyAction] = &{
    let mut acts = [KeyAction::CommonCancel; field::ACTS.len() + 2];
    let mut at = 0;
    while at < field::ACTS.len() {
        acts[at] = field::ACTS[at];
        at += 1;
    }
    acts[at] = KeyAction::ListAccept;

    acts
};

impl SearchInput for Field {
    fn empty() -> Self {
        Field::new("")
    }

    fn input(&self) -> pepe_ui::draw::InputView<'_> {
        Field::input(self)
    }
}

/// Что знает вкладка о раскладке.
fn keymap_info<'a>(inputs: &'a ScreenInputs) -> KeymapInfo<'a> {
    KeymapInfo {
        keymap: &inputs.settings.keymap,
        problems: &inputs.settings.key_problems,
    }
}

/// Вид вкладки.
pub(super) fn view(open: &OpenScreen, inputs: &ScreenInputs) -> KeysView {
    open.keys.view(
        keymap_info(inputs),
        SettingsScreen::held_modifiers(&inputs.views),
    )
}

/// Что делается после команды вкладки.
enum KeysOutcome {
    Nothing,
    /// Выбранная строка - в видимую часть списка.
    Reveal,
    /// Поиск сменился: выбрано первое найденное, список - сверху.
    SearchChanged,
    /// Строки `key.*` - в файл настроек; сообщение строки статуса об итоге.
    Store(Values, Option<String>),
    /// Окошко "Сбросить все сочетания?" с числом изменённых действий.
    AskResetAll(usize),
    ShowSection(usize),
    Close,
}

impl SettingsScreen {
    /// Шаг после команды вкладки.
    fn apply_keys_outcome(&mut self, step: KeysOutcome, cx: &mut Cx<Self>) {
        match step {
            KeysOutcome::Nothing => {}
            KeysOutcome::Reveal => {
                let Some(inputs) = self.screen_inputs(&cx.views()) else {
                    return;
                };
                let selected = self
                    .open
                    .get(&())
                    .and_then(|open| view(open, &inputs).selected);
                if let Some(line) = selected {
                    self.reveal(line, cx);
                }
            }
            KeysOutcome::SearchChanged => {
                if let Some(open) = self.open.get_mut(&(), cx) {
                    open.keys.select_first_found();
                    open.list_scroll = crate::widget::list::ListScroll::default();
                }
            }
            KeysOutcome::Store(values, notice) => {
                cx.send(ConfigMsg::Store(values));
                if let Some(notice) = notice {
                    cx.send(StatusMsg::Done(notice));
                }
            }
            KeysOutcome::AskResetAll(count) => {
                let question = PopupQuestion {
                    title: t(UiText::ResetAllQuestion).into(),
                    name: Phrase::ChangedCount(count).to_string(),
                    options: vec![
                        QuestionOption::danger(t(UiText::ResetShortcut)),
                        QuestionOption::new(t(UiText::Cancel)),
                    ],
                    primary: 1,
                    cancel: Some(1),
                    size: DialogWidth::Small,
                    ..PopupQuestion::default()
                };
                cx.ask::<Popup>(
                    PopupRequest::Question(question),
                    RESET,
                    SettingsScreenMsg::ResetAnswered,
                );
            }
            KeysOutcome::ShowSection(section) => self.show(section, cx),
            KeysOutcome::Close => self.close(cx),
        }
    }

    /// Ответ окошка "Сбросить все сочетания?": "Сбросить" удаляет строки `key.*`.
    pub(super) fn reset_answered(&mut self, reply: Reply<PopupAnswer>, cx: &mut Cx<Self>) {
        let Reply::Answered(PopupAnswer::Button {
            option: RESET_KEYS, ..
        }) = reply
        else {
            return;
        };
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        if let Some(open) = self.open.get_mut(&(), cx) {
            open.keys.close_popup();
        }
        cx.send(ConfigMsg::Store(keys_page::reset_all(keymap_info(&inputs))));
    }

    /// Строк 32 в видимой части списка вкладки: страница PgUp и PgDn.
    fn keys_page(&self, open: &OpenScreen, inputs: &ScreenInputs) -> usize {
        let (_, visible, _) = self.extent(open, inputs);
        let ui = f64::from(inputs.style.scale.ui);

        (visible / (f64::from(pepe_ui::draw::parts::SETTING_ROW_HEIGHT) * ui)).max(1.0) as usize
    }

    /// Действие поля: GitLab - Enter и Esc записывают набранное; вкладка "Клавиши" - строки,
    /// Enter - окошко записи, Esc - очистить поиск, а пустой - закрыть экран, Tab -
    /// разделы; остальное - полю.
    pub(super) fn field_act(&mut self, act: KeyAction, cx: &mut Cx<Self>) {
        let Some(open) = self.open.get(&()) else {
            return;
        };
        if open.gitlab.is_some() {
            if matches!(act, KeyAction::ListAccept | KeyAction::CommonCancel) {
                return self.submit_gitlab(cx);
            }
            if let Some(field) = self.open.get_mut(&(), cx).and_then(|it| it.gitlab.as_mut()) {
                field.act_with_clipboard(act, SettingsScreenMsg::Pasted, cx);
            }
            return;
        }
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let step = match act {
            KeyAction::FocusNext => KeysOutcome::ShowSection((KEYS + 1) % SECTIONS.len()),
            KeyAction::FocusPrev => {
                KeysOutcome::ShowSection((KEYS + SECTIONS.len() - 1) % SECTIONS.len())
            }
            _ => {
                let page = self.keys_page(open, &inputs);
                self.keys_list(act, page, &inputs, cx)
            }
        };
        self.apply_keys_outcome(step, cx);
    }

    /// Действие у списка и поля поиска.
    fn keys_list(
        &mut self,
        act: KeyAction,
        page: usize,
        inputs: &ScreenInputs,
        cx: &mut Cx<Self>,
    ) -> KeysOutcome {
        let Some(open) = self.open.get_mut(&(), cx) else {
            return KeysOutcome::Nothing;
        };
        let facts = keymap_info(inputs);
        let lines = open.keys.lines(facts);
        let selected = open.keys.selected_line(&lines).unwrap_or(0);
        let skip = |at: usize| lines[at].act().is_none();
        let shape = (lines.len(), page);
        if let Some(line) =
            pepe_lib::editor::list::next_selected(Some(act), selected, shape, false, skip)
        {
            open.keys.pick(&lines, line);
            return KeysOutcome::Reveal;
        }
        match act {
            KeyAction::ListAccept => {
                let Some(act) = lines.get(selected).and_then(KeyLine::act) else {
                    return KeysOutcome::Nothing;
                };
                let empty = facts.keymap.shortcuts(act).is_empty();
                open.keys
                    .open(act, (!empty).then_some(0), empty.then_some(0));

                KeysOutcome::Reveal
            }
            KeyAction::CommonCancel if open.keys.field().text().is_empty() => KeysOutcome::Close,
            KeyAction::CommonCancel => {
                open.keys.field_mut().set("");
                KeysOutcome::SearchChanged
            }
            act => {
                match open
                    .keys
                    .field_mut()
                    .act_with_clipboard(act, SettingsScreenMsg::Pasted, cx)
                {
                    FieldOutcome::Edited => KeysOutcome::SearchChanged,
                    _ => KeysOutcome::Nothing,
                }
            }
        }
    }

    /// Набор в поле.
    pub(super) fn typed(&mut self, text: &str, cx: &mut Cx<Self>) {
        let Some(open) = self.open.get_mut(&(), cx) else {
            return;
        };
        let edited = match open.gitlab.as_mut() {
            Some(field) => {
                field.insert_typed(text);
                false
            }
            None => open.keys.field_mut().insert_typed(text) == FieldOutcome::Edited,
        };
        if edited {
            self.apply_keys_outcome(KeysOutcome::SearchChanged, cx);
        }
    }

    /// Прочитанное из буфера - в поле поиска или узла GitLab; отказ - "буфер занят".
    pub(super) fn pasted(&mut self, pasted: ClipboardRead, cx: &mut Cx<Self>) {
        let text = match pasted {
            Ok(Some(clip)) => clip.text,
            Ok(None) => return,
            Err(_) => return cx.send(StatusMsg::Show(t(UiText::ClipboardBusy).into())),
        };
        let Some(open) = self.open.get_mut(&(), cx) else {
            return;
        };
        match open.gitlab.as_mut() {
            Some(field) => field.paste(&text),
            None if open.section == KEYS => {
                open.keys.field_mut().paste(&text);
                self.apply_keys_outcome(KeysOutcome::SearchChanged, cx);
            }
            None => {}
        }
    }

    /// Нажатие, пока поле берёт все сочетания: Tab - разделы; запись, поиск по нажатию,
    /// окошко записи.
    pub(super) fn handle_shortcut(&mut self, shortcut: Option<Shortcut>, cx: &mut Cx<Self>) {
        if let Some(recorded) = shortcut
            && recorded.key == KeyName::Tab
            && Mods::SHIFT.has(recorded.mods)
        {
            let step = match recorded.mods.has(Mods::SHIFT) {
                true => SECTIONS.len() - 1,
                false => 1,
            };
            return self
                .apply_keys_outcome(KeysOutcome::ShowSection((KEYS + step) % SECTIONS.len()), cx);
        }
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let keymap = &inputs.settings.keymap;
        let Some(open) = self.open.get_mut(&(), cx) else {
            return;
        };
        let keys = &mut open.keys;
        let step = if keys.is_recording() {
            match shortcut {
                Some(ESC) => {
                    keys.stop_recording();
                    KeysOutcome::Nothing
                }
                Some(ENTER) if keys.verdict(keymap).is_some_and(|it| it.can_confirm()) => {
                    confirm(keys, keymap)
                }
                Some(shortcut) => {
                    keys.record_input(RecordedInput::Shortcut(shortcut));
                    KeysOutcome::Nothing
                }
                None => {
                    keys.record_input(RecordedInput::Unknown);
                    KeysOutcome::Nothing
                }
            }
        } else if keys.by_press().is_some() {
            match shortcut {
                Some(ESC) => keys.toggle_press(),
                shortcut => keys.search_by_press(shortcut),
            }
            open.list_scroll = crate::widget::list::ListScroll::default();
            KeysOutcome::Nothing
        } else {
            popup_key(keys, shortcut, keymap)
        };
        self.apply_keys_outcome(step, cx);
    }

    /// Щелчок по месту `spot` вкладки; мимо окошка записи - оно закрыто.
    pub(super) fn press_key_spot(&mut self, spot: KeySpot, cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let settings = std::sync::Arc::clone(&inputs.settings);
        let keymap = &settings.keymap;
        let Some(open) = self.open.get_mut(&(), cx) else {
            return;
        };
        let inside = matches!(
            spot,
            KeySpot::PopupChip(_)
                | KeySpot::PopupRemove(_)
                | KeySpot::PopupAdd
                | KeySpot::Cancel
                | KeySpot::Confirm
                | KeySpot::Chip(..)
                | KeySpot::Add(_)
        );
        let keys = &mut open.keys;
        if !inside {
            keys.close_popup();
        }
        let lines = keys.lines(keymap_info(&inputs));
        let act = |line: usize| lines.get(line).and_then(KeyLine::act);
        let popup = keys.popup().copied();
        let step = match spot {
            KeySpot::ByPress => {
                keys.toggle_press();
                KeysOutcome::Nothing
            }
            KeySpot::Segment(segment) => {
                keys.set_segment(segment);
                open.list_scroll = crate::widget::list::ListScroll::default();
                KeysOutcome::Nothing
            }
            KeySpot::ResetAll => {
                let count = keys_page::changed_count(keymap);
                match count > 0 || !settings.key_problems.is_empty() {
                    true => KeysOutcome::AskResetAll(count),
                    false => KeysOutcome::Nothing,
                }
            }
            KeySpot::Confirm => confirm(keys, keymap),
            KeySpot::Row(line) | KeySpot::Problem(line) => {
                keys.pick(&lines, line);
                KeysOutcome::Nothing
            }
            KeySpot::Chip(line, chip) => {
                if let Some(act) = act(line) {
                    keys.open(act, Some(chip), Some(slot(keymap, act, chip)));
                }
                KeysOutcome::Nothing
            }
            KeySpot::Add(line) => {
                if let Some(act) = act(line) {
                    keys.open(act, None, Some(keymap.shortcuts(act).len()));
                }
                KeysOutcome::Nothing
            }
            KeySpot::Remove(line, chip) => match act(line) {
                Some(act) => KeysOutcome::Store(
                    keys_page::without(keymap, act, slot(keymap, act, chip)),
                    None,
                ),
                None => KeysOutcome::Nothing,
            },
            KeySpot::Reset(line) => match act(line).map(|act| (act, keys_page::reset(keymap, act)))
            {
                Some((_, Ok(values))) => KeysOutcome::Store(values, None),
                Some((act, Err(shortcut))) => {
                    keys.reset_collides(act, keymap.shortcuts(act).len(), shortcut);
                    KeysOutcome::Nothing
                }
                None => KeysOutcome::Nothing,
            },
            KeySpot::PopupChip(chip) => {
                keys.record_at(chip);
                KeysOutcome::Nothing
            }
            KeySpot::PopupAdd => {
                if let Some(popup) = popup {
                    keys.record_at(keymap.shortcuts(popup.act).len());
                }
                KeysOutcome::Nothing
            }
            KeySpot::PopupRemove(chip) => {
                keys.close_popup();
                match popup {
                    Some(popup) => {
                        KeysOutcome::Store(keys_page::without(keymap, popup.act, chip), None)
                    }
                    None => KeysOutcome::Nothing,
                }
            }
            KeySpot::Cancel => {
                keys.close_popup();
                KeysOutcome::Nothing
            }
        };
        self.apply_keys_outcome(step, cx);
    }
}

/// Основная кнопка окошка записи: записанное назначается (или запись начинается заново).
fn confirm(keys: &mut keys_page::KeysPage<Field>, keymap: &Bindings) -> KeysOutcome {
    match keys.confirm(keymap) {
        Some((values, notice)) => KeysOutcome::Store(values, notice),
        None => KeysOutcome::Nothing,
    }
}

/// Нажатие при открытом окошке записи, пока запись не идёт: стрелки - плашки, Enter - запись на
/// выбранной, Delete - снять её сочетание, Esc - закрыть.
fn popup_key(
    keys: &mut keys_page::KeysPage<Field>,
    shortcut: Option<Shortcut>,
    keymap: &Bindings,
) -> KeysOutcome {
    let Some(popup) = keys.popup().copied() else {
        return KeysOutcome::Nothing;
    };
    let count = keymap.shortcuts(popup.act).len();
    match shortcut {
        Some(ESC) => keys.close_popup(),
        Some(ENTER) => keys.record_focused(),
        Some(recorded) if recorded.mods == Mods::NONE => match recorded.key {
            KeyName::Left => keys.focus_step(-1, count),
            KeyName::Right => keys.focus_step(1, count),
            KeyName::Delete if popup.focus < count => {
                keys.close_popup();
                return KeysOutcome::Store(
                    keys_page::without(keymap, popup.act, popup.focus),
                    None,
                );
            }
            _ => {}
        },
        _ => {}
    }

    KeysOutcome::Nothing
}
