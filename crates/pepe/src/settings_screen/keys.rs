//! Вкладка "Клавиши": обрабатывает нажатия, щелчки и вставку в поле поиска. Новые сочетания
//! отправляет в `Config` строками `key.*`, а перед сбросом всех спрашивает через `Popup`.

use std::sync::Arc;

use pepe_lib::{
    config::settings::Settings,
    keymap::{
        Bindings,
        keys_page::{self, ENTER, ESC, KeyLine, KeymapInfo, RecordedInput, SearchInput, Values},
        keys_page_view::slot,
    },
};
use pepe_ui::{
    draw::parts::{KeySpot, KeysView},
    keys::{KeyAction, KeyName, Mods, Shortcut},
    text::{Phrase, UiText, t},
};

use super::{
    FocusedField, OpenScreen, ScreenInputs, SettingsScreen,
    msg::{PasteField, SettingsScreenMsg},
    rows::{KEYS, SECTIONS},
    view::SettingsKeys,
};
use crate::{
    config::{msg::ConfigMsg, view::CurrentSettings},
    exec::{
        ComputeView, Cx, Reply, TrackingReader, input::TextInput, view::HeldModifiers,
        work::RequestSlot,
    },
    popup::{
        Popup,
        msg::{DialogWidth, PopupAnswer, PopupQuestion, PopupRequest, QuestionOption},
    },
    system::ClipboardRead,
    widget::field::{self, Field, FieldOutcome},
};

const RESET: RequestSlot = RequestSlot::new("reset keys");
/// Кнопка "Сбросить" окошка.
const RESET_KEYS: usize = 0;

/// Вопрос, сбросить ли все сочетания, из которых изменено `count`.
pub(super) fn reset_question(count: usize) -> PopupQuestion {
    PopupQuestion {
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
    }
}

/// Действия поля поиска вкладки: правка текста, строки и страницы списка, Enter, Esc, Tab.
pub(super) const ACTS: &[KeyAction] = &{
    let mut actions = [KeyAction::CommonCancel; field::ACTS.len() + 8];
    let mut index = 0;
    while index < field::ACTS.len() {
        actions[index] = field::ACTS[index];
        index += 1;
    }
    let list_actions = [
        KeyAction::ListUp,
        KeyAction::ListDown,
        KeyAction::ListPageUp,
        KeyAction::ListPageDown,
        KeyAction::ListAccept,
        KeyAction::CommonCancel,
        KeyAction::FocusNext,
        KeyAction::FocusPrev,
    ];
    let mut offset = 0;
    while offset < list_actions.len() {
        actions[index + offset] = list_actions[offset];
        offset += 1;
    }

    actions
};

/// Действия поля узла GitLab: правка текста, Enter и Esc.
pub(super) const GITLAB_ACTS: &[KeyAction] = &{
    let mut actions = [KeyAction::CommonCancel; field::ACTS.len() + 2];
    let mut index = 0;
    while index < field::ACTS.len() {
        actions[index] = field::ACTS[index];
        index += 1;
    }
    actions[index] = KeyAction::ListAccept;

    actions
};

impl SearchInput for Field {
    fn empty() -> Self {
        Field::new("")
    }

    fn input(&self) -> pepe_ui::draw::InputView<'_> {
        Field::input(self)
    }
}

fn keymap_info(settings: &Settings) -> KeymapInfo<'_> {
    KeymapInfo {
        keymap: &settings.keymap,
        problems: &settings.key_problems,
    }
}

/// Содержимое вкладки. Обработчикам ввода нужно нынешнее, а показанное опубликовано
/// (`SettingsKeys`).
pub(super) fn view(screen: &OpenScreen, inputs: &ScreenInputs) -> KeysView {
    let held_modifiers = SettingsScreen::held_modifiers(&inputs.views);

    screen
        .keys
        .view(keymap_info(&inputs.settings), held_modifiers)
}

impl ComputeView<SettingsKeys> for OpenScreen {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Option<Arc<KeysView>> {
        if self.section != KEYS {
            return None;
        }
        let current_settings = views.read::<CurrentSettings>(&())?;
        let held_modifiers = views.read::<HeldModifiers>(&()).copied();
        let held_modifiers = held_modifiers.unwrap_or(Mods::NONE);
        let info = keymap_info(&current_settings.settings);

        Some(Arc::new(self.keys.view(info, held_modifiers)))
    }
}

/// Что сделать экрану после действия на вкладке.
enum KeysOutcome {
    Nothing,
    /// Прокрутить список к выбранной строке.
    Reveal,
    /// Поиск сменился: выбрать первое найденное и показать список с начала.
    SearchChanged,
    /// Записать строки `key.*` в файл настроек и показать сообщение в строке статуса.
    Store(Values, Option<Phrase>),
    /// Показать окошко "Сбросить все сочетания?" с числом изменённых действий.
    AskResetAll(usize),
    ShowSection(usize),
    Close,
}

impl SettingsScreen {
    fn apply_keys_outcome(&mut self, outcome: KeysOutcome, cx: &mut Cx<Self>) {
        match outcome {
            KeysOutcome::Nothing => {}
            KeysOutcome::Reveal => {
                let Some(inputs) = self.screen_inputs(&cx.views()) else {
                    return;
                };
                let selected = self
                    .screen
                    .get(&())
                    .and_then(|screen| view(screen, &inputs).selected);
                if let Some(line) = selected {
                    self.reveal(line, cx);
                }
            }
            KeysOutcome::SearchChanged => {
                if let Some(screen) = self.screen.get_mut(&(), cx) {
                    screen.keys.select_first_found();
                    screen.list_scroll = crate::widget::list::ListScroll::default();
                }
            }
            KeysOutcome::Store(values, notice) => {
                cx.send(ConfigMsg::Store(values));
                if let Some(notice) = notice {
                    cx.tell_done(UiText::SectionKeys, notice);
                }
            }
            KeysOutcome::AskResetAll(count) => {
                cx.ask::<Popup>(
                    PopupRequest::Question(reset_question(count)),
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
        if let Some(screen) = self.screen.get_mut(&(), cx) {
            screen.keys.close_popup();
        }
        let info = keymap_info(&inputs.settings);
        cx.send(ConfigMsg::Store(keys_page::reset_all(info)));
    }

    /// На сколько строк PgUp и PgDn сдвигают список вкладки.
    fn keys_page_rows(&self, screen: &OpenScreen, inputs: &ScreenInputs) -> usize {
        let (_, visible, _) = self.column_extent(screen, inputs);
        let ui = f64::from(inputs.style.scale.ui);

        (visible / (f64::from(pepe_ui::draw::parts::SETTING_ROW_HEIGHT) * ui)).max(1.0) as usize
    }

    /// Выполняет действие в поле. В поле GitLab Enter и Esc записывают набранное, остальное -
    /// правка текста. На вкладке "Клавиши" Tab переключает разделы, прочее решает `list_action`.
    pub(super) fn field_action(&mut self, action: KeyAction, cx: &mut Cx<Self>) {
        let Some(screen) = self.screen.get(&()) else {
            return;
        };
        if screen.font_list.is_some() {
            return self.font_list_action(action, cx);
        }
        if screen.rules.is_list_open() {
            return self.language_list_action(action, cx);
        }
        if screen.rules.is_pattern_edited() {
            return self.pattern_action(action, cx);
        }
        if screen.gitlab.is_some() {
            if matches!(action, KeyAction::ListAccept | KeyAction::CommonCancel) {
                return self.close_gitlab_field(action == KeyAction::ListAccept, cx);
            }
            if let Some(field) = self
                .screen
                .get_mut(&(), cx)
                .and_then(|screen| screen.gitlab.as_mut())
            {
                let on_paste = |clipboard| SettingsScreenMsg::Pasted(PasteField::Gitlab, clipboard);
                field.act_with_clipboard(action, on_paste, cx);
            }
            return;
        }
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let outcome = match action {
            KeyAction::FocusNext => KeysOutcome::ShowSection((KEYS + 1) % SECTIONS.len()),
            KeyAction::FocusPrev => {
                KeysOutcome::ShowSection((KEYS + SECTIONS.len() - 1) % SECTIONS.len())
            }
            _ => {
                let page_rows = self.keys_page_rows(screen, &inputs);
                self.list_action(action, page_rows, &inputs, cx)
            }
        };
        self.apply_keys_outcome(outcome, cx);
    }

    /// Выполняет действие над списком и полем поиска: стрелки выбирают строку, Enter открывает
    /// окошко записи, Esc очищает поиск, а при пустом закрывает экран.
    fn list_action(
        &mut self,
        action: KeyAction,
        page_rows: usize,
        inputs: &ScreenInputs,
        cx: &mut Cx<Self>,
    ) -> KeysOutcome {
        let Some(screen) = self.screen.get_mut(&(), cx) else {
            return KeysOutcome::Nothing;
        };
        let info = keymap_info(&inputs.settings);
        let lines = screen.keys.lines(info);
        let selected = screen.keys.selected_line(&lines).unwrap_or(0);
        let is_skipped = |line: usize| lines[line].act().is_none();
        let list_size = (lines.len(), page_rows);
        if let Some(line) = pepe_lib::editor::list::next_selected(
            Some(action),
            selected,
            list_size,
            false,
            is_skipped,
        ) {
            screen.keys.pick(&lines, line);
            return KeysOutcome::Reveal;
        }
        match action {
            KeyAction::ListAccept => {
                let Some(line_action) = lines.get(selected).and_then(KeyLine::act) else {
                    return KeysOutcome::Nothing;
                };
                let is_unassigned = info.keymap.shortcuts(line_action).is_empty();
                screen.keys.open(
                    line_action,
                    (!is_unassigned).then_some(0),
                    is_unassigned.then_some(0),
                );

                KeysOutcome::Reveal
            }
            KeyAction::CommonCancel if screen.keys.field().text().is_empty() => KeysOutcome::Close,
            KeyAction::CommonCancel => {
                screen.keys.field_mut().set("");
                KeysOutcome::SearchChanged
            }
            action => {
                match screen.keys.field_mut().act_with_clipboard(
                    action,
                    |clipboard| SettingsScreenMsg::Pasted(PasteField::KeySearch, clipboard),
                    cx,
                ) {
                    FieldOutcome::Edited => KeysOutcome::SearchChanged,
                    _ => KeysOutcome::Nothing,
                }
            }
        }
    }

    pub(super) fn insert_text(&mut self, text: &TextInput, cx: &mut Cx<Self>) {
        let Some(screen) = self.screen.get_mut(&(), cx) else {
            return;
        };
        let focused_field = screen.focused_field();
        if screen.field_mut().insert_typed(text) == FieldOutcome::Edited {
            self.field_edited(focused_field, cx);
        }
    }

    /// Текст поля `field` другой: найденное в нём ищется заново.
    fn field_edited(&mut self, field: Option<FocusedField>, cx: &mut Cx<Self>) {
        match field {
            Some(FocusedField::Keys { .. }) => {
                self.apply_keys_outcome(KeysOutcome::SearchChanged, cx);
            }
            Some(FocusedField::Fonts) => self.font_query_changed(cx),
            Some(FocusedField::Languages) => self.language_query_changed(cx),
            Some(FocusedField::Gitlab | FocusedField::RulePattern) | None => {}
        }
    }

    /// Вставляет прочитанное из буфера обмена в поле `target`; если курсор уже не в нём, ничего не
    /// делает.
    pub(super) fn paste_clipboard(
        &mut self,
        target: PasteField,
        clipboard: ClipboardRead,
        cx: &mut Cx<Self>,
    ) {
        let text = match clipboard {
            Ok(Some(content)) => content.text,
            Ok(None) => return,
            Err(error) => {
                return cx.tell_failure(UiText::Paste, error.of(UiText::Clipboard));
            }
        };
        let Some(screen) = self.screen.get_mut(&(), cx) else {
            return;
        };
        let focused_field = screen.focused_field();
        let is_target = match focused_field {
            Some(FocusedField::Gitlab) => target == PasteField::Gitlab,
            Some(FocusedField::Keys { .. }) => target == PasteField::KeySearch,
            Some(FocusedField::Fonts) => target == PasteField::FontSearch,
            Some(FocusedField::RulePattern) => target == PasteField::RulePattern,
            Some(FocusedField::Languages) => target == PasteField::LanguageSearch,
            None => false,
        };
        if is_target {
            screen.field_mut().paste(&text);
            self.field_edited(focused_field, cx);
        }
    }

    /// Обрабатывает нажатие, пока поле получает все сочетания. Tab переключает разделы, остальное
    /// идёт в запись, поиск по нажатию или окошко записи.
    pub(super) fn handle_shortcut(&mut self, shortcut: Option<Shortcut>, cx: &mut Cx<Self>) {
        if let Some(tab_shortcut) = shortcut
            && tab_shortcut.key == KeyName::Tab
            && Mods::SHIFT.has(tab_shortcut.mods)
        {
            let section_step = match tab_shortcut.mods.has(Mods::SHIFT) {
                true => SECTIONS.len() - 1,
                false => 1,
            };
            return self.apply_keys_outcome(
                KeysOutcome::ShowSection((KEYS + section_step) % SECTIONS.len()),
                cx,
            );
        }
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let keymap = &inputs.settings.keymap;
        let Some(screen) = self.screen.get_mut(&(), cx) else {
            return;
        };
        let keys = &mut screen.keys;
        let outcome = if keys.is_recording() {
            match shortcut {
                Some(ESC) => {
                    keys.stop_recording();
                    KeysOutcome::Nothing
                }
                Some(ENTER)
                    if keys
                        .verdict(keymap)
                        .is_some_and(|verdict| verdict.can_confirm()) =>
                {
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
            // Клавиша без сочетания найденного не меняет.
            if shortcut.is_some() {
                screen.list_scroll = crate::widget::list::ListScroll::default();
            }
            KeysOutcome::Nothing
        } else {
            popup_key(keys, shortcut, keymap)
        };
        self.apply_keys_outcome(outcome, cx);
    }

    /// Обрабатывает щелчок по месту `spot` вкладки; щелчок мимо окошка записи закрывает его.
    pub(super) fn press_key_spot(&mut self, spot: KeySpot, cx: &mut Cx<Self>) {
        let Some(inputs) = self.screen_inputs(&cx.views()) else {
            return;
        };
        let settings = std::sync::Arc::clone(&inputs.settings);
        let keymap = &settings.keymap;
        let Some(screen) = self.screen.get_mut(&(), cx) else {
            return;
        };
        let keeps_popup = matches!(
            spot,
            KeySpot::PopupBody
                | KeySpot::PopupChip(_)
                | KeySpot::PopupRemove(_)
                | KeySpot::PopupAdd
                | KeySpot::Cancel
                | KeySpot::Confirm
                | KeySpot::Chip(..)
                | KeySpot::Add(_)
        );
        let keys = &mut screen.keys;
        if !keeps_popup {
            keys.close_popup();
        }
        let lines = keys.lines(keymap_info(&inputs.settings));
        let line_action = |line: usize| lines.get(line).and_then(KeyLine::act);
        let popup = keys.popup().copied();
        let outcome = match spot {
            KeySpot::ByPress => {
                keys.toggle_press();
                screen.list_scroll = crate::widget::list::ListScroll::default();
                KeysOutcome::Nothing
            }
            KeySpot::Segment(segment) => {
                keys.set_segment(segment);
                screen.list_scroll = crate::widget::list::ListScroll::default();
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
                if let Some(action) = line_action(line) {
                    keys.open(action, Some(chip), Some(slot(keymap, action, chip)));
                }
                KeysOutcome::Nothing
            }
            KeySpot::Add(line) => {
                if let Some(action) = line_action(line) {
                    keys.open(action, None, Some(keymap.shortcuts(action).len()));
                }
                KeysOutcome::Nothing
            }
            KeySpot::Remove(line, chip) => match line_action(line) {
                Some(action) => KeysOutcome::Store(
                    keys_page::without(keymap, action, slot(keymap, action, chip)),
                    None,
                ),
                None => KeysOutcome::Nothing,
            },
            KeySpot::Reset(line) => {
                match line_action(line).map(|action| (action, keys_page::reset(keymap, action))) {
                    Some((_, Ok(values))) => KeysOutcome::Store(values, None),
                    Some((action, Err(shortcut))) => {
                        keys.reset_collides(action, keymap.shortcuts(action).len(), shortcut);
                        KeysOutcome::Nothing
                    }
                    None => KeysOutcome::Nothing,
                }
            }
            KeySpot::PopupBody => KeysOutcome::Nothing,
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
        self.apply_keys_outcome(outcome, cx);
    }
}

/// Нажимает основную кнопку окошка записи: назначает записанное или начинает запись заново.
fn confirm(keys: &mut keys_page::KeysPage<Field>, keymap: &Bindings) -> KeysOutcome {
    match keys.confirm(keymap) {
        Some((values, notice)) => KeysOutcome::Store(values, notice),
        None => KeysOutcome::Nothing,
    }
}

/// Обрабатывает нажатие в окошке записи, пока запись не идёт: стрелки выбирают плашку, Enter
/// начинает запись на её месте, Delete снимает её сочетание, Esc закрывает окошко.
fn popup_key(
    keys: &mut keys_page::KeysPage<Field>,
    shortcut: Option<Shortcut>,
    keymap: &Bindings,
) -> KeysOutcome {
    let Some(popup) = keys.popup().copied() else {
        return KeysOutcome::Nothing;
    };
    let shortcut_count = keymap.shortcuts(popup.act).len();
    match shortcut {
        Some(ESC) => keys.close_popup(),
        Some(ENTER) => keys.record_focused(),
        Some(pressed) if pressed.mods == Mods::NONE => match pressed.key {
            KeyName::Left => keys.focus_step(-1, shortcut_count),
            KeyName::Right => keys.focus_step(1, shortcut_count),
            KeyName::Delete if popup.focus < shortcut_count => {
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
