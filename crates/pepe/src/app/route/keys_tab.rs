//! Маршрутизация к вкладке "Клавиши" экрана настроек: нажатия (запись, поиск по нажатию,
//! поверхность, список и поле поиска), щелчки по её местам, запись `key.*` в файл настроек.

use pepe_ui::keys::{KeyName, Mods};
use winit::event::KeyEvent;

use crate::{
    app::{App, PasteTarget},
    chrome::{
        modal::Kind,
        settings_dialog::{
            KEYS, SECTIONS, form_frame,
            keys::{self, ENTER, ESC, Facts, Heard, Line},
            keys_view::slot,
        },
    },
    editor::{input_field::KeyOutcome, keys::shortcut},
    keymap::{Keymap, pressed::Pressed},
    paint::{self, Focus, KeySpot, KeysView},
};

/// Ошибки строк `key.*` по действиям.
type Problems = Vec<(pepe_ui::keys::Act, String)>;

impl App {
    /// Показана вкладка "Клавиши".
    pub(crate) fn keys_shown(&self) -> bool {
        self.chrome
            .setup_place()
            .is_some_and(|(section, _)| section == KEYS)
    }

    /// Раскладка и ошибки её строк: копия, чтобы править вкладку рядом с ними.
    fn key_facts(&self) -> (Keymap, Problems) {
        let settings = self.chrome.settings();

        (settings.keymap.clone(), settings.key_problems.clone())
    }

    /// Вид вкладки "Клавиши", если она показана.
    pub(crate) fn keys_view(&self) -> Option<KeysView> {
        if !self.keys_shown() {
            return None;
        }
        let settings = self.chrome.settings();
        let facts = Facts {
            keymap: &settings.keymap,
            problems: &settings.key_problems,
        };
        let held = crate::keymap::pressed::mods(self.mouse.modifiers());

        Some(self.chrome.setup().keys.view(facts, held))
    }

    /// Строки списка вкладки.
    fn key_lines(&self) -> Vec<Line> {
        let (keymap, problems) = self.key_facts();
        let facts = Facts {
            keymap: &keymap,
            problems: &problems,
        };

        self.chrome.setup().keys.lines(facts)
    }

    /// Нажатие во вкладке "Клавиши"; `true` - взято.
    pub(crate) fn keys_key(&mut self, event: &KeyEvent) -> bool {
        let pressed = Pressed::new(event, self.mouse.modifiers());

        self.keys_pressed(&pressed)
    }

    /// Нажатие `pressed` во вкладке "Клавиши"; `true` - взято. Пока идёт запись или поиск по
    /// нажатию, раскладка не работает: вкладка берёт всё. Не взятое идёт обычным путём
    /// (сочетания окна).
    pub(crate) fn keys_pressed(&mut self, pressed: &Pressed) -> bool {
        if !self.keys_shown() || self.chrome.modal_shown() {
            return false;
        }
        let stroke = pressed.stroke();
        // Tab и Shift+Tab - разделы, и запись они прерывают.
        if let Some(stroke) = stroke
            && stroke.key == KeyName::Tab
            && Mods::SHIFT.has(stroke.mods)
        {
            return self.keys_section(stroke.mods.has(Mods::SHIFT));
        }
        let (keymap, _) = self.key_facts();
        let tab = &mut self.chrome.setup_mut().keys;
        if tab.recording() {
            if !pressed.is_modifier() {
                match stroke {
                    Some(ESC) => tab.stop_recording(),
                    Some(ENTER)
                        if tab
                            .verdict(&keymap)
                            .is_some_and(|verdict| verdict.decided()) =>
                    {
                        self.keys_confirm();
                    }
                    Some(stroke) => tab.hear(Heard::Stroke(stroke)),
                    None => tab.hear(Heard::Unknown),
                }
            }
            self.redraw();
            return true;
        }
        if tab.by_press().is_some() {
            match stroke {
                _ if pressed.is_modifier() => {}
                Some(ESC) => tab.toggle_press(),
                stroke => tab.press_heard(stroke),
            }
            self.chrome.setup_mut().scroll.reset();
            self.redraw();
            return true;
        }
        if let Some(popup) = tab.popup().copied() {
            let count = keymap.strokes(popup.act).len();
            match stroke {
                Some(ESC) => tab.close_popup(),
                Some(ENTER) => tab.record_focused(),
                Some(stroke) if stroke.mods == Mods::NONE => match stroke.key {
                    KeyName::Left => tab.focus_step(-1, count),
                    KeyName::Right => tab.focus_step(1, count),
                    KeyName::Delete if popup.focus < count => {
                        tab.close_popup();
                        self.store_all(keys::without(&keymap, popup.act, popup.focus));
                    }
                    _ => {}
                },
                _ => {}
            }
            self.redraw();
            return true;
        }
        self.keys_list_key(pressed, stroke)
    }

    /// Нажатие у списка и поля поиска: стрелки и страницы - строки, Enter - поверхность записи,
    /// Esc - очистить поиск, а пустой - закрыть настройки; остальное - полю.
    fn keys_list_key(&mut self, pressed: &Pressed, stroke: Option<pepe_ui::keys::Stroke>) -> bool {
        let lines = self.key_lines();
        let tab = &self.chrome.setup().keys;
        let picked = tab.picked(&lines).unwrap_or(0);
        let page = self.keys_page();
        let shape = (lines.len(), page);
        let skip = |at: usize| lines[at].act().is_none();
        if let Some(line) = crate::editor::keys::pick(&pressed.logical, picked, shape, false, skip)
        {
            self.chrome.setup_mut().keys.pick(&lines, line);
            self.reveal_setup();
            self.redraw();
            return true;
        }
        match stroke {
            Some(ENTER) => {
                if let Some(act) = lines.get(picked).and_then(Line::act) {
                    let (keymap, _) = self.key_facts();
                    let empty = keymap.strokes(act).is_empty();
                    let record = empty.then_some(0);
                    let chip = (!empty).then_some(0);
                    self.chrome.setup_mut().keys.open(act, chip, record);
                    self.reveal_setup();
                    self.redraw();
                }
                return true;
            }
            Some(ESC) => {
                let field = self.chrome.setup_mut().keys.field_mut();
                match field.text.is_empty() {
                    true => self.close_setup(),
                    false => {
                        field.set(String::new());
                        self.keys_searched();
                    }
                }
                return true;
            }
            _ => {}
        }
        let letter = shortcut(&pressed.logical, pressed.physical);
        let modifiers = self.mouse.modifiers();
        let text = pressed.text.as_deref();
        let field = self.chrome.setup_mut().keys.field_mut();
        match field.key(&pressed.logical, text, letter, modifiers) {
            KeyOutcome::Passed => return false,
            KeyOutcome::Moved => {}
            KeyOutcome::Edited => self.keys_searched(),
            KeyOutcome::Copy(cut) => {
                if let (Some(text), Some(clipboard)) = (field.selected_text(), &self.clipboard) {
                    clipboard.copy(text);
                    self.line_copy = None;
                    if cut {
                        field.erase(true, false);
                        self.keys_searched();
                    }
                }
            }
            KeyOutcome::Paste if self.pasting.is_some() => {
                self.show_notice(crate::editor::keys::CLIPBOARD_BUSY.into());
            }
            KeyOutcome::Paste => {
                if let Some(clipboard) = &self.clipboard {
                    clipboard.paste();
                    self.pasting = Some(PasteTarget::Keys);
                }
            }
        }
        self.redraw();

        true
    }

    /// Ответ буфера обмена на вставку в поле поиска вкладки: первая строка текста.
    pub(crate) fn keys_pasted(&mut self, text: &str) {
        if self.keys_shown() {
            let line = text.lines().next().unwrap_or_default().trim();
            self.chrome.setup_mut().keys.field_mut().insert(line);
            self.keys_searched();
        }
    }

    /// Поиск изменился: выбрано первое найденное, список - сверху.
    fn keys_searched(&mut self) {
        self.chrome.setup_mut().keys.searched();
        self.chrome.setup_mut().scroll.reset();
        self.redraw();
    }

    /// Tab (`back` - Shift+Tab): соседний раздел.
    fn keys_section(&mut self, back: bool) -> bool {
        let step = if back { SECTIONS.len() - 1 } else { 1 };
        self.open_setup((KEYS + step) % SECTIONS.len());

        true
    }

    /// Строк 32 в видимой части списка вкладки: страница PgUp и PgDn.
    fn keys_page(&mut self) -> usize {
        let (Some(view), Some(surface)) = (self.keys_view(), &self.surface) else {
            return 1;
        };
        let (area, scale) = form_frame(surface.window(), self.split);
        let (_, visible) = self.painter.keys_extent(scale, &view, area);

        (visible / (paint::FORM_ROW * scale)).max(1.0) as usize
    }

    /// Основная кнопка поверхности: записанное назначается (или запись начинается заново).
    pub(crate) fn keys_confirm(&mut self) {
        let (keymap, _) = self.key_facts();
        if let Some((values, notice)) = self.chrome.setup_mut().keys.confirm(&keymap) {
            self.store_all(values);
            if let Some(notice) = notice {
                self.done(notice);
            }
        }
        self.redraw();
    }

    /// Щелчок по месту `spot` вкладки. Щелчок мимо поверхности записи закрывает её.
    pub(crate) fn keys_click(&mut self, spot: KeySpot) {
        let lines = self.key_lines();
        let (keymap, problems) = self.key_facts();
        let act = |line: usize| lines.get(line).and_then(Line::act);
        let tab = &mut self.chrome.setup_mut().keys;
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
            tab.close_popup();
        }
        let popup = tab.popup().copied();
        match spot {
            KeySpot::ByPress => tab.toggle_press(),
            KeySpot::Segment(segment) => {
                tab.set_segment(segment);
                self.chrome.setup_mut().scroll.reset();
            }
            KeySpot::ResetAll => {
                let count = keys::changed(&keymap);
                if count > 0 || !problems.is_empty() {
                    self.open_modal(Kind::ResetKeys(count), Focus::Button(1));
                }
            }
            KeySpot::Row(line) | KeySpot::Problem(line) => tab.pick(&lines, line),
            KeySpot::Chip(line, chip) => {
                if let Some(act) = act(line) {
                    tab.open(act, Some(chip), Some(slot(&keymap, act, chip)));
                }
            }
            KeySpot::Add(line) => {
                if let Some(act) = act(line) {
                    tab.open(act, None, Some(keymap.strokes(act).len()));
                }
            }
            KeySpot::Remove(line, chip) => {
                if let Some(act) = act(line) {
                    let at = slot(&keymap, act, chip);
                    self.store_all(keys::without(&keymap, act, at));
                }
            }
            KeySpot::Reset(line) => {
                if let Some(act) = act(line) {
                    match keys::reset(&keymap, act) {
                        Ok(values) => self.store_all(values),
                        Err(stroke) => {
                            let slot = keymap.strokes(act).len();
                            tab.reset_collides(act, slot, stroke);
                        }
                    }
                }
            }
            KeySpot::PopupChip(chip) => tab.record_at(chip),
            KeySpot::PopupAdd => {
                if let Some(popup) = popup {
                    tab.record_at(keymap.strokes(popup.act).len());
                }
            }
            KeySpot::PopupRemove(chip) => {
                if let Some(popup) = popup {
                    tab.close_popup();
                    self.store_all(keys::without(&keymap, popup.act, chip));
                }
            }
            KeySpot::Cancel => tab.close_popup(),
            KeySpot::Confirm => self.keys_confirm(),
        }
        self.redraw();
    }

    /// Ответ окошка "Сбросить все сочетания?": строки `key.*` удаляются.
    pub(crate) fn keys_reset_all(&mut self) {
        let (keymap, problems) = self.key_facts();
        let facts = Facts {
            keymap: &keymap,
            problems: &problems,
        };
        self.chrome.setup_mut().keys.close_popup();
        self.store_all(keys::reset_all(facts));
    }

    /// Окно потеряло фокус: запись прерывается, плашки без изменений.
    pub(crate) fn keys_unfocused(&mut self) {
        if self.chrome.setup().keys.recording() {
            self.chrome.setup_mut().keys.stop_recording();
            self.redraw();
        }
    }

    /// Модификаторы сменились: идущая запись показывает зажатые.
    pub(crate) fn keys_held(&mut self) {
        if self.keys_shown() && self.chrome.setup().keys.capturing() {
            self.redraw();
        }
    }

    /// Отрезок списка вкладки, который должен быть виден: выбранная строка.
    pub(crate) fn keys_reveal(&mut self, scale: f32) -> Option<(f32, f32)> {
        let view = self.keys_view()?;

        self.painter.keys_span(scale, &view, view.picked?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::status::BackgroundWork;
    use pepe_ui::keys::Act;
    use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

    /// Нажатие клавиши `key` на месте `code` с модификаторами `mods` и набранным `text`.
    fn press(app: &mut App, (key, code): (Key, KeyCode), mods: Mods, text: Option<&str>) -> bool {
        let state = [
            (Mods::CTRL, ModifiersState::CONTROL),
            (Mods::ALT, ModifiersState::ALT),
            (Mods::SHIFT, ModifiersState::SHIFT),
            (Mods::SUPER, ModifiersState::SUPER),
        ];
        let held = (state.into_iter())
            .filter(|(mods_of, _)| mods.has(*mods_of))
            .fold(ModifiersState::empty(), |all, (_, held)| all | held);
        app.mouse.modifiers_changed(held);
        let pressed = Pressed {
            logical: key,
            physical: PhysicalKey::Code(code),
            text: text.map(Into::into),
            repeat: false,
            mods,
        };
        let taken = app.keys_pressed(&pressed);
        app.mouse.modifiers_changed(ModifiersState::empty());

        taken
    }

    fn named(key: NamedKey, code: KeyCode) -> (Key, KeyCode) {
        (Key::Named(key), code)
    }

    fn letter(letter: &str, code: KeyCode) -> (Key, KeyCode) {
        (Key::Character(letter.into()), code)
    }

    fn enter() -> (Key, KeyCode) {
        named(NamedKey::Enter, KeyCode::Enter)
    }

    fn escape() -> (Key, KeyCode) {
        named(NamedKey::Escape, KeyCode::Escape)
    }

    /// Строка действия `act` в списке вкладки.
    fn line(app: &App, act: Act) -> usize {
        let lines = app.key_lines();

        lines
            .iter()
            .position(|line| line.act() == Some(act))
            .unwrap()
    }

    /// Вкладка "Клавиши" с запись настроек в очередь: значения остаются в `pending`.
    fn keys_tab() -> (App, std::sync::mpsc::Receiver<crate::app::Event>) {
        let (mut app, events) = crate::app::tests::with_tab("a.txt", "a");
        app.begin(BackgroundWork::SavingSettings);
        app.open_setup(KEYS);

        (app, events)
    }

    #[test]
    fn recording_writes_the_stroke_and_does_not_run_it() {
        let (mut app, _events) = keys_tab();
        for (typed, code) in [
            ("д", KeyCode::KeyL),
            ("у", KeyCode::KeyE),
            ("б", KeyCode::Comma),
        ] {
            assert!(press(
                &mut app,
                letter(typed, code),
                Mods::NONE,
                Some(typed)
            ));
        }
        assert_eq!(app.key_lines().len(), 2);
        // Enter - поверхность выбранной строки без записи, ещё Enter - запись на первой плашке.
        assert!(press(&mut app, enter(), Mods::NONE, None));
        let popup = app.chrome.setup().keys.popup().copied().unwrap();
        assert_eq!(popup.act, Act::EditDuplicate);
        assert!(!app.chrome.setup().keys.recording());
        press(&mut app, enter(), Mods::NONE, None);
        assert!(app.chrome.setup().keys.recording());
        // Ctrl+W во время записи записывается, а не закрывает вкладку.
        assert!(press(
            &mut app,
            letter("w", KeyCode::KeyW),
            Mods::CTRL,
            None
        ));
        assert_eq!(app.tabs.len(), 1);
        assert!(app.keys_shown());
        let view = app.keys_view().unwrap();
        let shown = view.popup.unwrap();
        assert_eq!(shown.main, Some(("Назначить".to_owned(), false)));
        // Повторный Enter назначает: строка `key.*` уходит в запись файла настроек.
        press(&mut app, enter(), Mods::NONE, None);
        assert_eq!(
            app.chrome.setup().pending.last(),
            Some(&("key.edit.duplicate".to_owned(), Some("Ctrl+W".to_owned())))
        );
        assert!(app.chrome.setup().keys.popup().is_none());
        // Пустой поиск: Esc очищает, затем закрывает настройки.
        press(&mut app, escape(), Mods::NONE, None);
        assert!(app.chrome.setup().keys.field().text.is_empty() && app.keys_shown());
        press(&mut app, escape(), Mods::NONE, None);
        assert!(app.chrome.setup_place().is_none());
    }

    #[test]
    fn collision_offers_replace_and_writes_both_lines() {
        let (mut app, _events) = keys_tab();
        let at = line(&app, Act::CodeSignature);
        app.keys_click(KeySpot::Add(at));
        assert!(app.chrome.setup().keys.recording());
        press(&mut app, letter("b", KeyCode::KeyB), Mods::CTRL, None);
        let popup = app.keys_view().unwrap().popup.unwrap();
        assert_eq!(popup.main, Some(("Заменить".to_owned(), false)));
        assert_eq!(
            popup.verdict.unwrap().text,
            "Уже у \"Перейти к определению\""
        );
        // Esc отменяет запись, второй - закрывает поверхность; запись в файл не идёт.
        press(&mut app, escape(), Mods::NONE, None);
        assert!(!app.chrome.setup().keys.recording());
        assert!(app.chrome.setup().keys.popup().is_some());
        press(&mut app, escape(), Mods::NONE, None);
        assert!(app.chrome.setup().keys.popup().is_none());
        assert!(app.chrome.setup().pending.is_empty());
        // То же сочетание тому же действию - "Уже назначено", без основной кнопки.
        app.keys_click(KeySpot::Add(at));
        press(&mut app, letter("p", KeyCode::KeyP), Mods::CTRL, None);
        let popup = app.keys_view().unwrap().popup.unwrap();
        assert_eq!(popup.verdict.unwrap().text, "Уже назначено");
        assert_eq!(popup.main, None);
        // Потеря фокуса прерывает запись.
        app.keys_unfocused();
        assert!(!app.chrome.setup().keys.recording());
        // "+", открывший поверхность, закрывает её повторным щелчком.
        app.keys_click(KeySpot::Add(at));
        assert!(app.chrome.setup().keys.popup().is_none());
        app.keys_click(KeySpot::Add(at));
        press(&mut app, letter("b", KeyCode::KeyB), Mods::CTRL, None);
        app.keys_click(KeySpot::Confirm);
        let pending = &app.chrome.setup().pending;
        assert!(pending.contains(&("key.code.definition".to_owned(), Some("none".to_owned()))));
        assert!(pending.contains(&(
            "key.code.signature".to_owned(),
            Some("Ctrl+P, Ctrl+B".to_owned())
        )));
        assert_eq!(
            app.notice.as_deref(),
            Some("Ctrl+B снято с \"Перейти к определению\"")
        );
    }

    #[test]
    fn search_by_press_finds_the_act_and_toggles_off() {
        let (mut app, _events) = keys_tab();
        app.keys_click(KeySpot::ByPress);
        assert!(app.chrome.setup().keys.capturing());
        // Нажатие не выполняется: Ctrl+W не закрывает вкладку.
        press(&mut app, letter("w", KeyCode::KeyW), Mods::CTRL, None);
        assert_eq!(app.tabs.len(), 1);
        press(&mut app, letter("d", KeyCode::KeyD), Mods::CTRL, None);
        let acts: Vec<Act> = app.key_lines().iter().filter_map(Line::act).collect();
        assert_eq!(acts, [Act::EditDuplicate]);
        app.keys_click(KeySpot::ByPress);
        assert_eq!(app.chrome.setup().keys.by_press(), None);
        app.keys_click(KeySpot::ByPress);
        press(&mut app, escape(), Mods::NONE, None);
        assert_eq!(app.chrome.setup().keys.by_press(), None);
        assert!(app.keys_shown());
    }

    #[test]
    fn reset_removes_the_line_and_reset_all_asks_first() {
        let (mut app, _events) = keys_tab();
        let (settings, _) =
            crate::chrome::settings::parse("key.edit.duplicate = Alt+D\nkey.find.file = Ctrl+P\n");
        app.apply_settings(settings, Vec::new());
        let at = line(&app, Act::EditDuplicate);
        app.keys_click(KeySpot::Reset(at));
        assert_eq!(
            app.chrome.setup().pending.last(),
            Some(&("key.edit.duplicate".to_owned(), None))
        );
        app.keys_click(KeySpot::ResetAll);
        assert!(app.chrome.modal_shown());
        app.keys_reset_all();
        let pending = &app.chrome.setup().pending;
        assert!(pending.contains(&("key.find.file".to_owned(), None)));
        // Крестик плашки снимает сочетание.
        let at = line(&app, Act::EditRedo);
        app.keys_click(KeySpot::Remove(at, 1));
        assert_eq!(
            app.chrome.setup().pending.last(),
            Some(&("key.edit.redo".to_owned(), Some("Ctrl+Shift+Z".to_owned())))
        );
    }

    #[test]
    fn tab_switches_sections_and_other_keys_go_their_way() {
        let (mut app, _events) = keys_tab();
        assert!(press(
            &mut app,
            named(NamedKey::Tab, KeyCode::Tab),
            Mods::NONE,
            None
        ));
        assert_eq!(
            app.chrome.setup_place().map(|(section, _)| section),
            Some(KEYS + 1)
        );
        app.open_setup(KEYS);
        // Ctrl+, не берёт вкладка: оно идёт обычным путём и закрывает настройки.
        let comma = letter(",", KeyCode::Comma);
        assert!(!press(&mut app, comma, Mods::CTRL, None));
        // Стрелка вниз выбирает следующую строку.
        let first = app.chrome.setup().keys.picked(&app.key_lines());
        press(
            &mut app,
            named(NamedKey::ArrowDown, KeyCode::ArrowDown),
            Mods::NONE,
            None,
        );
        let next = app.chrome.setup().keys.picked(&app.key_lines());
        assert_eq!(next, first.map(|first| first + 1));
    }
}
