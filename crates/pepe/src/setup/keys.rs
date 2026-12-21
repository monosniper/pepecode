//! Вкладка "Клавиши" (C22): нажатия (запись, поиск по нажатию, поверхность, список и поле
//! поиска), щелчки по её местам, вставка в поле. Итог - строки `key.*` в `Config`, сброс всех -
//! окошком `Popup`.

use pepe_lib::keymap::{
    Bindings,
    tab::{self, ENTER, ESC, Facts, Heard, Line, Typed, Values},
    tab_view::slot,
};
use pepe_ui::{
    draw::pen::{KeySpot, KeysView},
    keys::{Act as K, KeyName, Mods, Stroke},
    text::{Phrase, Text, t},
};

use super::msg::SetupMsg;
use super::{
    Open, Sees, Setup,
    rows::{KEYS, SECTIONS},
};
use crate::{
    config::msg::ConfigMsg,
    exec::{Cx, Reply, work::RequestSlot},
    popup::{
        Popup,
        msg::{Ask, Choice, Picked, Question, Size},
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
pub(super) const ACTS: &[K] = &{
    let mut acts = [K::CommonCancel; field::ACTS.len() + 8];
    let mut at = 0;
    while at < field::ACTS.len() {
        acts[at] = field::ACTS[at];
        at += 1;
    }
    let more = [
        K::ListUp,
        K::ListDown,
        K::ListPageUp,
        K::ListPageDown,
        K::ListAccept,
        K::CommonCancel,
        K::FocusNext,
        K::FocusPrev,
    ];
    let mut next = 0;
    while next < more.len() {
        acts[at + next] = more[next];
        next += 1;
    }

    acts
};

/// Что берёт поле узла GitLab: поле, Enter и Esc.
pub(super) const GITLAB_ACTS: &[K] = &{
    let mut acts = [K::CommonCancel; field::ACTS.len() + 2];
    let mut at = 0;
    while at < field::ACTS.len() {
        acts[at] = field::ACTS[at];
        at += 1;
    }
    acts[at] = K::ListAccept;

    acts
};

impl Typed for Field {
    fn empty() -> Self {
        Field::new("")
    }

    fn input(&self) -> pepe_ui::draw::Input<'_> {
        Field::input(self)
    }
}

/// Что знает вкладка о раскладке.
fn facts<'a>(sees: &'a Sees) -> Facts<'a> {
    Facts {
        keymap: &sees.settings.keymap,
        problems: &sees.settings.key_problems,
    }
}

/// Вид вкладки.
pub(super) fn view(open: &Open, sees: &Sees) -> KeysView {
    open.keys.view(facts(sees), Setup::held(&sees.seen))
}

/// Что делается после команды вкладки.
enum Step {
    Nothing,
    /// Выбранная строка - в видимую часть списка.
    Reveal,
    /// Поиск сменился: выбрано первое найденное, список - сверху.
    Searched,
    /// Строки `key.*` - в файл настроек; сообщение строки статуса об итоге.
    Store(Values, Option<String>),
    /// Окошко "Сбросить все сочетания?" с числом изменённых действий.
    AskResetAll(usize),
    Section(usize),
    Close,
}

impl Setup {
    /// Шаг после команды вкладки.
    fn keys_step(&mut self, step: Step, cx: &mut Cx<Self>) {
        match step {
            Step::Nothing => {}
            Step::Reveal => {
                let Some(sees) = self.sees(&cx.views()) else {
                    return;
                };
                let picked = self.open.get(&()).and_then(|open| view(open, &sees).picked);
                if let Some(line) = picked {
                    self.reveal(line, cx);
                }
            }
            Step::Searched => {
                if let Some(open) = self.open.get_mut(&(), cx) {
                    open.keys.searched();
                    open.sight = crate::widget::list::ListScroll::default();
                }
            }
            Step::Store(values, notice) => {
                cx.send(ConfigMsg::Store(values));
                if let Some(notice) = notice {
                    cx.send(StatusMsg::Done(notice));
                }
            }
            Step::AskResetAll(count) => {
                let question = Question {
                    title: t(Text::ResetAllQuestion).into(),
                    name: Phrase::ChangedCount(count).to_string(),
                    options: vec![
                        Choice::danger(t(Text::ResetStroke)),
                        Choice::new(t(Text::Cancel)),
                    ],
                    primary: 1,
                    cancel: Some(1),
                    size: Size::Small,
                    ..Question::default()
                };
                cx.ask::<Popup>(Ask::Question(question), RESET, SetupMsg::Reset);
            }
            Step::Section(section) => self.show(section, cx),
            Step::Close => self.close(cx),
        }
    }

    /// Ответ окошка "Сбросить все сочетания?": "Сбросить" удаляет строки `key.*`.
    pub(super) fn reset_answered(&mut self, reply: Reply<Picked>, cx: &mut Cx<Self>) {
        let Reply::Answered(Picked::Option {
            option: RESET_KEYS, ..
        }) = reply
        else {
            return;
        };
        let Some(sees) = self.sees(&cx.views()) else {
            return;
        };
        if let Some(open) = self.open.get_mut(&(), cx) {
            open.keys.close_popup();
        }
        cx.send(ConfigMsg::Store(tab::reset_all(facts(&sees))));
    }

    /// Строк 32 в видимой части списка вкладки: страница PgUp и PgDn.
    fn keys_page(&self, open: &Open, sees: &Sees) -> usize {
        let (_, visible, _) = self.extent(open, sees);
        let ui = f64::from(sees.look.scale.ui);

        (visible / (f64::from(pepe_ui::draw::pen::FORM_ROW) * ui)).max(1.0) as usize
    }

    /// Действие поля: GitLab - Enter и Esc записывают набранное; вкладка "Клавиши" - строки,
    /// Enter - поверхность записи, Esc - очистить поиск, а пустой - закрыть экран, Tab -
    /// разделы; остальное - полю.
    pub(super) fn field_act(&mut self, act: K, cx: &mut Cx<Self>) {
        let Some(open) = self.open.get(&()) else {
            return;
        };
        if open.gitlab.is_some() {
            if matches!(act, K::ListAccept | K::CommonCancel) {
                return self.submit_gitlab(cx);
            }
            if let Some(field) = self.open.get_mut(&(), cx).and_then(|it| it.gitlab.as_mut()) {
                field.act_with_clipboard(act, SetupMsg::Pasted, cx);
            }
            return;
        }
        let Some(sees) = self.sees(&cx.views()) else {
            return;
        };
        let step = match act {
            K::FocusNext => Step::Section((KEYS + 1) % SECTIONS.len()),
            K::FocusPrev => Step::Section((KEYS + SECTIONS.len() - 1) % SECTIONS.len()),
            _ => {
                let page = self.keys_page(open, &sees);
                self.keys_list(act, page, &sees, cx)
            }
        };
        self.keys_step(step, cx);
    }

    /// Действие у списка и поля поиска.
    fn keys_list(&mut self, act: K, page: usize, sees: &Sees, cx: &mut Cx<Self>) -> Step {
        let Some(open) = self.open.get_mut(&(), cx) else {
            return Step::Nothing;
        };
        let facts = facts(sees);
        let lines = open.keys.lines(facts);
        let picked = open.keys.picked(&lines).unwrap_or(0);
        let skip = |at: usize| lines[at].act().is_none();
        let shape = (lines.len(), page);
        if let Some(line) = pepe_lib::editor::list::pick(Some(act), picked, shape, false, skip) {
            open.keys.pick(&lines, line);
            return Step::Reveal;
        }
        match act {
            K::ListAccept => {
                let Some(act) = lines.get(picked).and_then(Line::act) else {
                    return Step::Nothing;
                };
                let empty = facts.keymap.strokes(act).is_empty();
                open.keys
                    .open(act, (!empty).then_some(0), empty.then_some(0));

                Step::Reveal
            }
            K::CommonCancel if open.keys.field().text().is_empty() => Step::Close,
            K::CommonCancel => {
                open.keys.field_mut().set("");
                Step::Searched
            }
            act => match open
                .keys
                .field_mut()
                .act_with_clipboard(act, SetupMsg::Pasted, cx)
            {
                FieldOutcome::Edited => Step::Searched,
                _ => Step::Nothing,
            },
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
            self.keys_step(Step::Searched, cx);
        }
    }

    /// Прочитанное из буфера - в поле поиска или узла GitLab; отказ - "буфер занят".
    pub(super) fn pasted(&mut self, pasted: ClipboardRead, cx: &mut Cx<Self>) {
        let text = match pasted {
            Ok(Some(clip)) => clip.text,
            Ok(None) => return,
            Err(_) => return cx.send(StatusMsg::Show(t(Text::ClipboardBusy).into())),
        };
        let Some(open) = self.open.get_mut(&(), cx) else {
            return;
        };
        match open.gitlab.as_mut() {
            Some(field) => field.paste(&text),
            None if open.section == KEYS => {
                open.keys.field_mut().paste(&text);
                self.keys_step(Step::Searched, cx);
            }
            None => {}
        }
    }

    /// Нажатие, пока поле берёт все сочетания: Tab - разделы; запись, поиск по нажатию,
    /// поверхность записи.
    pub(super) fn stroke(&mut self, stroke: Option<Stroke>, cx: &mut Cx<Self>) {
        if let Some(stroke) = stroke
            && stroke.key == KeyName::Tab
            && Mods::SHIFT.has(stroke.mods)
        {
            let step = match stroke.mods.has(Mods::SHIFT) {
                true => SECTIONS.len() - 1,
                false => 1,
            };
            return self.keys_step(Step::Section((KEYS + step) % SECTIONS.len()), cx);
        }
        let Some(sees) = self.sees(&cx.views()) else {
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
                    Step::Nothing
                }
                Some(ENTER) if keys.verdict(keymap).is_some_and(|it| it.decided()) => {
                    confirm(keys, keymap)
                }
                Some(stroke) => {
                    keys.hear(Heard::Stroke(stroke));
                    Step::Nothing
                }
                None => {
                    keys.hear(Heard::Unknown);
                    Step::Nothing
                }
            }
        } else if keys.by_press().is_some() {
            match stroke {
                Some(ESC) => keys.toggle_press(),
                stroke => keys.press_heard(stroke),
            }
            open.sight = crate::widget::list::ListScroll::default();
            Step::Nothing
        } else {
            popup_key(keys, stroke, keymap)
        };
        self.keys_step(step, cx);
    }

    /// Щелчок по месту `spot` вкладки; мимо поверхности записи - она закрыта.
    pub(super) fn keys_spot(&mut self, spot: KeySpot, cx: &mut Cx<Self>) {
        let Some(sees) = self.sees(&cx.views()) else {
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
        let lines = keys.lines(facts(&sees));
        let act = |line: usize| lines.get(line).and_then(Line::act);
        let popup = keys.popup().copied();
        let step = match spot {
            KeySpot::ByPress => {
                keys.toggle_press();
                Step::Nothing
            }
            KeySpot::Segment(segment) => {
                keys.set_segment(segment);
                open.sight = crate::widget::list::ListScroll::default();
                Step::Nothing
            }
            KeySpot::ResetAll => {
                let count = tab::changed(keymap);
                match count > 0 || !settings.key_problems.is_empty() {
                    true => Step::AskResetAll(count),
                    false => Step::Nothing,
                }
            }
            KeySpot::Confirm => confirm(keys, keymap),
            KeySpot::Row(line) | KeySpot::Problem(line) => {
                keys.pick(&lines, line);
                Step::Nothing
            }
            KeySpot::Chip(line, chip) => {
                if let Some(act) = act(line) {
                    keys.open(act, Some(chip), Some(slot(keymap, act, chip)));
                }
                Step::Nothing
            }
            KeySpot::Add(line) => {
                if let Some(act) = act(line) {
                    keys.open(act, None, Some(keymap.strokes(act).len()));
                }
                Step::Nothing
            }
            KeySpot::Remove(line, chip) => match act(line) {
                Some(act) => Step::Store(tab::without(keymap, act, slot(keymap, act, chip)), None),
                None => Step::Nothing,
            },
            KeySpot::Reset(line) => match act(line).map(|act| (act, tab::reset(keymap, act))) {
                Some((_, Ok(values))) => Step::Store(values, None),
                Some((act, Err(stroke))) => {
                    keys.reset_collides(act, keymap.strokes(act).len(), stroke);
                    Step::Nothing
                }
                None => Step::Nothing,
            },
            KeySpot::PopupChip(chip) => {
                keys.record_at(chip);
                Step::Nothing
            }
            KeySpot::PopupAdd => {
                if let Some(popup) = popup {
                    keys.record_at(keymap.strokes(popup.act).len());
                }
                Step::Nothing
            }
            KeySpot::PopupRemove(chip) => {
                keys.close_popup();
                match popup {
                    Some(popup) => Step::Store(tab::without(keymap, popup.act, chip), None),
                    None => Step::Nothing,
                }
            }
            KeySpot::Cancel => {
                keys.close_popup();
                Step::Nothing
            }
        };
        self.keys_step(step, cx);
    }
}

/// Основная кнопка поверхности: записанное назначается (или запись начинается заново).
fn confirm(keys: &mut tab::KeysTab<Field>, keymap: &Bindings) -> Step {
    match keys.confirm(keymap) {
        Some((values, notice)) => Step::Store(values, notice),
        None => Step::Nothing,
    }
}

/// Нажатие при открытой поверхности без записи: стрелки - плашки, Enter - запись на выбранной,
/// Delete - снять её сочетание, Esc - закрыть.
fn popup_key(keys: &mut tab::KeysTab<Field>, stroke: Option<Stroke>, keymap: &Bindings) -> Step {
    let Some(popup) = keys.popup().copied() else {
        return Step::Nothing;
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
                return Step::Store(tab::without(keymap, popup.act, popup.focus), None);
            }
            _ => {}
        },
        _ => {}
    }

    Step::Nothing
}
