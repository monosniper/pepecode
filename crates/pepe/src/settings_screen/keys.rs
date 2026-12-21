//! Вкладка "Клавиши" (C22): нажатия (запись, поиск по нажатию, поверхность, список и поле
//! поиска), щелчки по её местам, вставка в поле. Итог - строки `key.*` в `Config`, сброс всех -
//! окошком `Popup`.

use pepe_lib::keymap::{
    Bindings,
    tab::{self, ENTER, ESC, KeymapInfo, KeysRow, RecordedInput, SearchInput, Values},
    tab_view::slot,
};
use pepe_ui::{
    draw::pen::{KeySpot, KeysView},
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
        msg::{DialogWidth, PopupAnswer, PopupRequest, Question, QuestionOption},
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
fn keymap_info<'a>(sees: &'a ScreenInputs) -> KeymapInfo<'a> {
    KeymapInfo {
        keymap: &sees.settings.keymap,
        problems: &sees.settings.key_problems,
    }
}

/// Вид вкладки.
pub(super) fn view(open: &OpenScreen, sees: &ScreenInputs) -> KeysView {
    open.keys.view(
        keymap_info(sees),
        SettingsScreen::held_modifiers(&sees.seen),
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
                let Some(sees) = self.screen_inputs(&cx.views()) else {
                    return;
                };
                let picked = self.open.get(&()).and_then(|open| view(open, &sees).picked);
                if let Some(line) = picked {
                    self.reveal(line, cx);
                }
            }
            KeysOutcome::SearchChanged => {
                if let Some(open) = self.open.get_mut(&(), cx) {
                    open.keys.select_first_found();
                    open.sight = crate::widget::list::ListScroll::default();
                }
            }
            KeysOutcome::Store(values, notice) => {
                cx.send(ConfigMsg::Store(values));
                if let Some(notice) = notice {
                    cx.send(StatusMsg::Done(notice));
                }
            }
            KeysOutcome::AskResetAll(count) => {
                let question = Question {
                    title: t(UiText::ResetAllQuestion).into(),
                    name: Phrase::ChangedCount(count).to_string(),
                    options: vec![
                        QuestionOption::danger(t(UiText::ResetStroke)),
                        QuestionOption::new(t(UiText::Cancel)),
                    ],
                    primary: 1,
                    cancel: Some(1),
                    size: DialogWidth::Small,
                    ..Question::default()
                };
                cx.ask::<Popup>(
                    PopupRequest::Question(question),
                    RESET,
                    SettingsScreenMsg::Reset,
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
        let Some(sees) = self.screen_inputs(&cx.views()) else {
            return;
        };
        if let Some(open) = self.open.get_mut(&(), cx) {
            open.keys.close_popup();
        }
        cx.send(ConfigMsg::Store(tab::reset_all(keymap_info(&sees))));
    }

    /// Строк 32 в видимой части списка вкладки: страница PgUp и PgDn.
    fn keys_page(&self, open: &OpenScreen, sees: &ScreenInputs) -> usize {
        let (_, visible, _) = self.extent(open, sees);
        let ui = f64::from(sees.look.scale.ui);

        (visible / (f64::from(pepe_ui::draw::pen::FORM_ROW) * ui)).max(1.0) as usize
    }

    /// Действие поля: GitLab - Enter и Esc записывают набранное; вкладка "Клавиши" - строки,
    /// Enter - поверхность записи, Esc - очистить поиск, а пустой - закрыть экран, Tab -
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
        let Some(sees) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let step = match act {
            KeyAction::FocusNext => KeysOutcome::ShowSection((KEYS + 1) % SECTIONS.len()),
            KeyAction::FocusPrev => {
                KeysOutcome::ShowSection((KEYS + SECTIONS.len() - 1) % SECTIONS.len())
            }
            _ => {
                let page = self.keys_page(open, &sees);
                self.keys_list(act, page, &sees, cx)
            }
        };
        self.apply_keys_outcome(step, cx);
    }

    /// Действие у списка и поля поиска.
    fn keys_list(
        &mut self,
        act: KeyAction,
        page: usize,
        sees: &ScreenInputs,
        cx: &mut Cx<Self>,
    ) -> KeysOutcome {
        let Some(open) = self.open.get_mut(&(), cx) else {
            return KeysOutcome::Nothing;
        };
        let facts = keymap_info(sees);
        let lines = open.keys.lines(facts);
        let picked = open.keys.selected_line(&lines).unwrap_or(0);
        let skip = |at: usize| lines[at].act().is_none();
        let shape = (lines.len(), page);
        if let Some(line) =
            pepe_lib::editor::list::next_selected(Some(act), picked, shape, false, skip)
        {
            open.keys.pick(&lines, line);
            return KeysOutcome::Reveal;
        }
        match act {
            KeyAction::ListAccept => {
                let Some(act) = lines.get(picked).and_then(KeysRow::act) else {
                    return KeysOutcome::Nothing;
                };
                let empty = facts.keymap.strokes(act).is_empty();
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
    /// поверхность записи.
    pub(super) fn handle_shortcut(&mut self, stroke: Option<Shortcut>, cx: &mut Cx<Self>) {
        if let Some(stroke) = stroke
            && stroke.key == KeyName::Tab
            && Mods::SHIFT.has(stroke.mods)
        {
            let step = match stroke.mods.has(Mods::SHIFT) {
                true => SECTIONS.len() - 1,
                false => 1,
            };
            return self
                .apply_keys_outcome(KeysOutcome::ShowSection((KEYS + step) % SECTIONS.len()), cx);
        }
        let Some(sees) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let keymap = &sees.settings.keymap;
        let Some(open) = self.open.get_mut(&(), cx) else {
            return;
        };
        let keys = &mut open.keys;
        let step = if keys.recording() {
            match stroke {
                Some(ESC) => {
                    keys.stop_recording();
                    KeysOutcome::Nothing
                }
                Some(ENTER) if keys.verdict(keymap).is_some_and(|it| it.can_confirm()) => {
                    confirm(keys, keymap)
                }
                Some(stroke) => {
                    keys.record_input(RecordedInput::Stroke(stroke));
                    KeysOutcome::Nothing
                }
                None => {
                    keys.record_input(RecordedInput::Unknown);
                    KeysOutcome::Nothing
                }
            }
        } else if keys.by_press().is_some() {
            match stroke {
                Some(ESC) => keys.toggle_press(),
                stroke => keys.search_by_press(stroke),
            }
            open.sight = crate::widget::list::ListScroll::default();
            KeysOutcome::Nothing
        } else {
            popup_key(keys, stroke, keymap)
        };
        self.apply_keys_outcome(step, cx);
    }

    /// Щелчок по месту `spot` вкладки; мимо поверхности записи - она закрыта.
    pub(super) fn press_keys_spot(&mut self, spot: KeySpot, cx: &mut Cx<Self>) {
        let Some(sees) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let settings = std::sync::Arc::clone(&sees.settings);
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
        let lines = keys.lines(keymap_info(&sees));
        let act = |line: usize| lines.get(line).and_then(KeysRow::act);
        let popup = keys.popup().copied();
        let step = match spot {
            KeySpot::ByPress => {
                keys.toggle_press();
                KeysOutcome::Nothing
            }
            KeySpot::Segment(segment) => {
                keys.set_segment(segment);
                open.sight = crate::widget::list::ListScroll::default();
                KeysOutcome::Nothing
            }
            KeySpot::ResetAll => {
                let count = tab::changed(keymap);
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
                    keys.open(act, None, Some(keymap.strokes(act).len()));
                }
                KeysOutcome::Nothing
            }
            KeySpot::Remove(line, chip) => match act(line) {
                Some(act) => {
                    KeysOutcome::Store(tab::without(keymap, act, slot(keymap, act, chip)), None)
                }
                None => KeysOutcome::Nothing,
            },
            KeySpot::Reset(line) => match act(line).map(|act| (act, tab::reset(keymap, act))) {
                Some((_, Ok(values))) => KeysOutcome::Store(values, None),
                Some((act, Err(stroke))) => {
                    keys.reset_collides(act, keymap.strokes(act).len(), stroke);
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
                    keys.record_at(keymap.strokes(popup.act).len());
                }
                KeysOutcome::Nothing
            }
            KeySpot::PopupRemove(chip) => {
                keys.close_popup();
                match popup {
                    Some(popup) => KeysOutcome::Store(tab::without(keymap, popup.act, chip), None),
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

/// Основная кнопка поверхности: записанное назначается (или запись начинается заново).
fn confirm(keys: &mut tab::KeysTab<Field>, keymap: &Bindings) -> KeysOutcome {
    match keys.confirm(keymap) {
        Some((values, notice)) => KeysOutcome::Store(values, notice),
        None => KeysOutcome::Nothing,
    }
}

/// Нажатие при открытой поверхности без записи: стрелки - плашки, Enter - запись на выбранной,
/// Delete - снять её сочетание, Esc - закрыть.
fn popup_key(
    keys: &mut tab::KeysTab<Field>,
    stroke: Option<Shortcut>,
    keymap: &Bindings,
) -> KeysOutcome {
    let Some(popup) = keys.popup().copied() else {
        return KeysOutcome::Nothing;
    };
    let count = keymap.strokes(popup.act).len();
    match stroke {
        Some(ESC) => keys.close_popup(),
        Some(ENTER) => keys.record_focused(),
        Some(stroke) if stroke.mods == Mods::NONE => match stroke.key {
            KeyName::Left => keys.focus_step(-1, count),
            KeyName::Right => keys.focus_step(1, count),
            KeyName::Delete if popup.focus < count => {
                keys.close_popup();
                return KeysOutcome::Store(tab::without(keymap, popup.act, popup.focus), None);
            }
            _ => {}
        },
        _ => {}
    }

    KeysOutcome::Nothing
}
