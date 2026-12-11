//! Команды вкладки "Клавиши" экрана настроек: нажатия (запись, поиск по нажатию, поверхность,
//! список и поле поиска), щелчки по её местам, поле поиска мышью и вставкой, вид. Буфер обмена -
//! вопросом `Board`; остальное чужое (запись файла настроек, окошко, прокрутка к строке) - шагом
//! `KeysStep` маршрутизатору.

use pepe_ui::keys::{KeyName, Mods, Stroke};

use crate::app::Fx;
use crate::{
    chrome::{
        setup::Setup,
        setup::settings_dialog::{
            KEYS, SECTIONS,
            keys::{self, ENTER, ESC, Facts, Heard, Line, Values},
            keys_view::slot,
        },
    },
    config::settings::Settings,
    editor::board::{Board, msg::BoardMsg},
    editor::{input_field::Field, input_field::KeyOutcome},
    keymap::{Bindings, msg::Press},
    paint::{KeySpot, KeysView},
};

/// Что маршрутизатор делает после команды вкладки.
#[derive(Debug, PartialEq)]
pub(crate) enum KeysStep {
    /// Нажатие не вкладки: идёт обычным путём.
    Passed,
    /// Взято, на экране ничего не меняется.
    Taken,
    Redraw,
    /// Выбранная строка - в видимую часть списка.
    Reveal,
    /// Строки `key.*` - в файл настроек; сообщение строки статуса об итоге.
    Store(Values, Option<String>),
    /// Окошко "Сбросить все сочетания?" с числом изменённых действий.
    AskResetAll(usize),
    /// Раздел с этим номером.
    Section(usize),
    Close,
}

impl Setup {
    /// Показана вкладка "Клавиши".
    pub(crate) fn keys_shown(&self) -> bool {
        self.dialog
            .shown
            .is_some_and(|(section, _)| section == KEYS)
    }

    fn key_facts(now: &Settings) -> Facts<'_> {
        Facts {
            keymap: &now.keymap,
            problems: &now.key_problems,
        }
    }

    /// Вид вкладки при зажатых `held`, если она показана; `now` - действующие настройки.
    pub(crate) fn keys_view(&self, held: Mods, now: &Settings) -> Option<KeysView> {
        let shown = self.keys_shown();

        shown.then(|| self.dialog.keys.view(Self::key_facts(now), held))
    }

    /// Строки списка вкладки.
    pub(crate) fn key_lines(&self, now: &Settings) -> Vec<Line> {
        self.dialog.keys.lines(Self::key_facts(now))
    }

    /// Поле поиска вкладки, если она показана.
    pub(crate) fn keys_field(&self) -> Option<&Field> {
        self.keys_shown().then(|| self.dialog.keys.field())
    }

    /// Нажатие `pressed` во вкладке; `page` - строк в странице списка. Пока идёт запись или
    /// поиск по нажатию, раскладка не работает: вкладка берёт всё. Не взятое идёт обычным путём (сочетания окна).
    pub(crate) fn keys_press(
        &mut self,
        pressed: &Press,
        page: usize,
        now: &Settings,
        fx: &mut Fx<Setup>,
    ) -> KeysStep {
        if !self.keys_shown() {
            return KeysStep::Passed;
        }
        let stroke = pressed.stroke;
        // Tab и Shift+Tab - разделы, и запись они прерывают.
        if let Some(stroke) = stroke
            && stroke.key == KeyName::Tab
            && Mods::SHIFT.has(stroke.mods)
        {
            let step = if stroke.mods.has(Mods::SHIFT) {
                SECTIONS.len() - 1
            } else {
                1
            };

            return KeysStep::Section((KEYS + step) % SECTIONS.len());
        }
        if self.dialog.keys.recording() {
            return self.keys_record(pressed, stroke, &now.keymap);
        }
        if self.dialog.keys.by_press().is_some() {
            let tab = &mut self.dialog.keys;
            match stroke {
                _ if pressed.modifier => {}
                Some(ESC) => tab.toggle_press(),
                stroke => tab.press_heard(stroke),
            }
            self.dialog.scroll.reset();

            return KeysStep::Redraw;
        }
        if self.dialog.keys.popup().is_some() {
            return self.keys_popup_key(stroke, &now.keymap);
        }
        self.keys_list_key(pressed, (stroke, page), now, fx)
    }

    /// Нажатие во время записи сочетания.
    fn keys_record(
        &mut self,
        pressed: &Press,
        stroke: Option<Stroke>,
        keymap: &Bindings,
    ) -> KeysStep {
        if pressed.modifier {
            return KeysStep::Redraw;
        }
        let tab = &mut self.dialog.keys;
        match stroke {
            Some(ESC) => tab.stop_recording(),
            Some(ENTER) if tab.verdict(keymap).is_some_and(|verdict| verdict.decided()) => {
                return self.keys_confirm(keymap);
            }
            Some(stroke) => tab.hear(Heard::Stroke(stroke)),
            None => tab.hear(Heard::Unknown),
        }

        KeysStep::Redraw
    }

    /// Нажатие при открытой поверхности без записи: стрелки - плашки, Enter - запись на
    /// выбранной, Delete - снять её сочетание, Esc - закрыть.
    fn keys_popup_key(&mut self, stroke: Option<Stroke>, keymap: &Bindings) -> KeysStep {
        let tab = &mut self.dialog.keys;
        let Some(popup) = tab.popup().copied() else {
            return KeysStep::Taken;
        };
        let count = keymap.strokes(popup.act).len();
        match stroke {
            Some(ESC) => tab.close_popup(),
            Some(ENTER) => tab.record_focused(),
            Some(stroke) if stroke.mods == Mods::NONE => match stroke.key {
                KeyName::Left => tab.focus_step(-1, count),
                KeyName::Right => tab.focus_step(1, count),
                KeyName::Delete if popup.focus < count => {
                    tab.close_popup();
                    let values = keys::without(keymap, popup.act, popup.focus);

                    return KeysStep::Store(values, None);
                }
                _ => {}
            },
            _ => {}
        }

        KeysStep::Redraw
    }

    /// Нажатие у списка и поля поиска: стрелки и страницы - строки, Enter - поверхность записи,
    /// Esc - очистить поиск, а пустой - закрыть настройки; остальное - полю.
    fn keys_list_key(
        &mut self,
        pressed: &Press,
        (stroke, page): (Option<Stroke>, usize),
        now: &Settings,
        fx: &mut Fx<Setup>,
    ) -> KeysStep {
        let lines = self.key_lines(now);
        let picked = self.dialog.keys.picked(&lines).unwrap_or(0);
        let skip = |at: usize| lines[at].act().is_none();
        let shape = (lines.len(), page);
        if let Some(line) = crate::editor::keys::pick(pressed.act, picked, shape, false, skip) {
            self.dialog.keys.pick(&lines, line);
            return KeysStep::Reveal;
        }
        match stroke {
            Some(ENTER) => {
                let Some(act) = lines.get(picked).and_then(Line::act) else {
                    return KeysStep::Taken;
                };
                let empty = now.keymap.strokes(act).is_empty();
                (self.dialog.keys).open(act, (!empty).then_some(0), empty.then_some(0));

                return KeysStep::Reveal;
            }
            Some(ESC) if self.dialog.keys.field().text.is_empty() => return KeysStep::Close,
            Some(ESC) => {
                self.dialog.keys.field_mut().set(String::new());
                return self.keys_searched();
            }
            _ => {}
        }
        let text = pressed.text.as_deref();
        let field = self.dialog.keys.field_mut();
        match field.key(pressed.act, text, pressed.mods()) {
            KeyOutcome::Passed => KeysStep::Passed,
            KeyOutcome::Moved => KeysStep::Redraw,
            KeyOutcome::Edited => self.keys_searched(),
            KeyOutcome::Copy(cut) => match field.selected_text() {
                Some(text) => self.keys_ask(Some(cut), text, fx),
                None => KeysStep::Redraw,
            },
            KeyOutcome::Paste => self.keys_ask(None, String::new(), fx),
        }
    }

    /// Вопрос `Board` о поле поиска: выделенное `text` - в буфер (`Some(cut)`, вырезанное
    /// стирается после записи) или чтение буфера (`None`).
    fn keys_ask(&mut self, cut: Option<bool>, text: String, fx: &mut Fx<Setup>) -> KeysStep {
        let (ticket, asker) = fx.ask::<Board>();
        self.clips.wait(ticket, cut);
        match cut {
            Some(_) => fx.to(BoardMsg::Copy {
                text,
                lines: false,
                asker,
            }),
            None => fx.to(BoardMsg::Paste { asker }),
        }

        KeysStep::Redraw
    }

    /// Поиск изменился: выбрано первое найденное, список - сверху.
    fn keys_searched(&mut self) -> KeysStep {
        self.dialog.keys.searched();
        self.dialog.scroll.reset();

        KeysStep::Redraw
    }

    /// Выделенное в поле поиска вырезано.
    pub(crate) fn keys_cut(&mut self) {
        self.dialog.keys.field_mut().erase(true, false);
        self.keys_searched();
    }

    /// Прочитанное из буфера - в поле поиска: первая строка текста; `false` - вкладка не
    /// показана.
    pub(crate) fn keys_paste(&mut self, text: &str) -> bool {
        if !self.keys_shown() {
            return false;
        }
        let line = text.lines().next().unwrap_or_default().trim();
        self.dialog.keys.field_mut().insert(line);
        self.keys_searched();

        true
    }

    /// Нажатие в поле поиска (символ `at`, `count`-е подряд, `extend` - с Shift) закрывает
    /// поверхность записи; `false` - вкладка не показана.
    pub(crate) fn keys_field_press(&mut self, at: usize, count: usize, extend: bool) -> bool {
        if !self.keys_shown() {
            return false;
        }
        self.dialog.keys.close_popup();
        self.dialog.keys.field_mut().press(at, count, extend);

        true
    }

    /// Выделение в поле поиска тянется к символу `at`; `false` - вкладка не показана.
    pub(crate) fn keys_field_pull(&mut self, at: usize) -> bool {
        if self.keys_shown() {
            self.dialog.keys.field_mut().place(at, true);
        }

        self.keys_shown()
    }

    /// Основная кнопка поверхности: записанное назначается (или запись начинается заново).
    fn keys_confirm(&mut self, keymap: &Bindings) -> KeysStep {
        match self.dialog.keys.confirm(keymap) {
            Some((values, notice)) => KeysStep::Store(values, notice),
            None => KeysStep::Redraw,
        }
    }

    /// Щелчок по месту `spot` вкладки. Щелчок мимо поверхности записи закрывает её.
    pub(crate) fn keys_click(&mut self, spot: KeySpot, now: &Settings) -> KeysStep {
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
        if !inside {
            self.dialog.keys.close_popup();
        }
        match spot {
            KeySpot::ByPress => self.dialog.keys.toggle_press(),
            KeySpot::Segment(segment) => {
                self.dialog.keys.set_segment(segment);
                self.dialog.scroll.reset();
            }
            KeySpot::ResetAll => {
                let count = keys::changed(&now.keymap);
                if count > 0 || !now.key_problems.is_empty() {
                    return KeysStep::AskResetAll(count);
                }
            }
            KeySpot::Confirm => return self.keys_confirm(&now.keymap),
            KeySpot::Row(line) | KeySpot::Problem(line) => {
                let lines = self.key_lines(now);
                self.dialog.keys.pick(&lines, line);
            }
            spot => return self.keys_chip_click(spot, now),
        }

        KeysStep::Redraw
    }

    /// Щелчок по плашке, "+", крестику или сбросу строки и по местам поверхности.
    fn keys_chip_click(&mut self, spot: KeySpot, now: &Settings) -> KeysStep {
        let lines = self.key_lines(now);
        let act = |line: usize| lines.get(line).and_then(Line::act);
        let keymap = &now.keymap;
        let tab = &mut self.dialog.keys;
        let popup = tab.popup().copied();
        let values = match spot {
            KeySpot::Chip(line, chip) => {
                if let Some(act) = act(line) {
                    tab.open(act, Some(chip), Some(slot(keymap, act, chip)));
                }
                None
            }
            KeySpot::Add(line) => {
                if let Some(act) = act(line) {
                    tab.open(act, None, Some(keymap.strokes(act).len()));
                }
                None
            }
            KeySpot::Remove(line, chip) => {
                act(line).map(|act| keys::without(keymap, act, slot(keymap, act, chip)))
            }
            KeySpot::Reset(line) => match act(line).map(|act| (act, keys::reset(keymap, act))) {
                Some((_, Ok(values))) => Some(values),
                Some((act, Err(stroke))) => {
                    tab.reset_collides(act, keymap.strokes(act).len(), stroke);
                    None
                }
                None => None,
            },
            KeySpot::PopupChip(chip) => {
                tab.record_at(chip);
                None
            }
            KeySpot::PopupAdd => {
                if let Some(popup) = popup {
                    tab.record_at(keymap.strokes(popup.act).len());
                }
                None
            }
            KeySpot::PopupRemove(chip) => {
                tab.close_popup();
                popup.map(|popup| keys::without(keymap, popup.act, chip))
            }
            KeySpot::Cancel => {
                tab.close_popup();
                None
            }
            _ => None,
        };

        values.map_or(KeysStep::Redraw, |values| KeysStep::Store(values, None))
    }

    /// Щелчок на экране настроек мимо вкладки и её поверхности: поверхность закрывается;
    /// `false` - вкладка не показана.
    pub(crate) fn keys_miss(&mut self) -> bool {
        if self.keys_shown() {
            self.dialog.keys.close_popup();
        }

        self.keys_shown()
    }

    /// Ответ окошка "Сбросить все сочетания?": удаляемые строки `key.*`.
    pub(crate) fn keys_reset_all(&mut self, now: &Settings) -> Values {
        self.dialog.keys.close_popup();

        keys::reset_all(Self::key_facts(now))
    }

    /// Окно потеряло фокус: запись прерывается, плашки без изменений; `true` - она шла.
    pub(crate) fn keys_unfocused(&mut self) -> bool {
        let recording = self.dialog.keys.recording();
        if recording {
            self.dialog.keys.stop_recording();
        }

        recording
    }

    /// Идёт запись или поиск по нажатию во вкладке: зажатые модификаторы на экране.
    pub(crate) fn keys_capturing(&self) -> bool {
        self.keys_shown() && self.dialog.keys.capturing()
    }

    #[cfg(test)]
    pub(crate) fn keys_search(&mut self, text: String) {
        self.dialog.keys.field_mut().set(text);
    }

    #[cfg(test)]
    pub(crate) fn tune_keys(&mut self, change: impl FnOnce(&mut keys::KeysTab)) {
        change(&mut self.dialog.keys);
    }
}
