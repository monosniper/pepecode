//! Маршрутизация к вкладке "Клавиши" экрана настроек: нажатие и щелчок - команде `Chrome`,
//! её шаг - записи файла настроек, окошку, буферу обмена, прокрутке.

use winit::event::KeyEvent;

use crate::{
    app::{App, PasteTarget, command},
    chrome::{
        keys_commands::KeysStep,
        modal::{Kind, RESET_KEYS},
        settings_dialog::form_frame,
    },
    editor::keys::CLIPBOARD_BUSY,
    keymap::pressed::{Pressed, mods},
    paint::{self, Focus, KeySpot, KeysView},
};

impl App {
    /// Вид вкладки "Клавиши", если она показана.
    pub(crate) fn keys_view(&self) -> Option<KeysView> {
        self.chrome.keys_view(mods(self.mouse.modifiers()))
    }

    /// Нажатие во вкладке "Клавиши"; `true` - взято.
    pub(crate) fn keys_key(&mut self, event: &KeyEvent) -> bool {
        self.keys_pressed(&Pressed::new(event, self.mouse.modifiers()))
    }

    /// Нажатие `pressed` во вкладке "Клавиши"; `true` - взято, не взятое идёт обычным путём.
    pub(crate) fn keys_pressed(&mut self, pressed: &Pressed) -> bool {
        if !self.chrome.keys_shown() {
            return false;
        }
        let (modifiers, page) = (self.mouse.modifiers(), self.keys_page());
        let step = command!(self.chrome, |chrome, _| chrome
            .keys_press(pressed, modifiers, page));
        let taken = step != Some(KeysStep::Passed);
        self.keys_step(step.unwrap_or(KeysStep::Redraw));

        taken
    }

    /// Щелчок по месту `spot` вкладки.
    pub(crate) fn keys_click(&mut self, spot: KeySpot) {
        let step = command!(self.chrome, |chrome, _| chrome.keys_click(spot));
        self.keys_step(step.unwrap_or(KeysStep::Redraw));
        self.redraw();
    }

    /// Шаг после команды вкладки.
    fn keys_step(&mut self, step: KeysStep) {
        match step {
            KeysStep::Passed | KeysStep::Taken => {}
            KeysStep::Redraw => self.redraw(),
            KeysStep::Reveal => {
                self.reveal_setup();
                self.redraw();
            }
            KeysStep::Store(values, notice) => {
                self.store_all(values);
                notice.into_iter().for_each(|notice| self.done(notice));
                self.redraw();
            }
            KeysStep::AskResetAll(count) => {
                self.open_modal(Kind::ResetKeys(count), Focus::Button(1))
            }
            KeysStep::Section(section) => self.open_setup(section),
            KeysStep::Close => self.close_setup(),
            KeysStep::Copy(cut, text) => self.keys_copy(cut, text),
            KeysStep::Paste if self.board.busy() => self.show_notice(CLIPBOARD_BUSY.into()),
            KeysStep::Paste => drop(self.board.ask_paste(PasteTarget::Keys)),
        }
    }

    /// Ctrl+C или Ctrl+X (`cut`) в поле поиска вкладки с выделенным `text`.
    fn keys_copy(&mut self, cut: bool, text: Option<String>) {
        if let (Some(text), true) = (text, self.board.ready()) {
            self.board.copy_selected(text);
            if cut {
                self.chrome.keys_cut();
            }
        }
        self.redraw();
    }

    /// Ответ буфера обмена на вставку в поле поиска вкладки.
    pub(crate) fn keys_pasted(&mut self, text: Option<String>) {
        if let Some(text) = text
            && self.chrome.keys_paste(&text)
        {
            self.redraw();
        }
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

    /// Кнопка `button` окошка "Сбросить все сочетания?": "Сбросить" удаляет строки `key.*`.
    pub(crate) fn keys_reset_all(&mut self, button: usize) {
        if button == RESET_KEYS {
            let values = self.chrome.keys_reset_all();
            self.store_all(values);
        }
    }

    /// Окно потеряло фокус: запись прерывается.
    pub(crate) fn keys_unfocused(&mut self) {
        if self.chrome.keys_unfocused() {
            self.redraw();
        }
    }

    /// Модификаторы сменились: идущая запись показывает зажатые.
    pub(crate) fn keys_held(&mut self) {
        if self.chrome.keys_capturing() {
            self.redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::{
        settings_dialog::{KEYS, keys::Line},
        status::BackgroundWork,
    };
    use pepe_ui::keys::{Act, Mods};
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
        let lines = app.chrome.key_lines();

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
        assert_eq!(app.chrome.key_lines().len(), 2);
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
        assert!(app.chrome.keys_shown());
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
        assert!(app.chrome.setup().keys.field().text.is_empty() && app.chrome.keys_shown());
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
            app.notice.text(),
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
        let acts: Vec<Act> = app
            .chrome
            .key_lines()
            .iter()
            .filter_map(Line::act)
            .collect();
        assert_eq!(acts, [Act::EditDuplicate]);
        app.keys_click(KeySpot::ByPress);
        assert_eq!(app.chrome.setup().keys.by_press(), None);
        app.keys_click(KeySpot::ByPress);
        press(&mut app, escape(), Mods::NONE, None);
        assert_eq!(app.chrome.setup().keys.by_press(), None);
        assert!(app.chrome.keys_shown());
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
        app.keys_reset_all(RESET_KEYS);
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
        let first = app.chrome.setup().keys.picked(&app.chrome.key_lines());
        press(
            &mut app,
            named(NamedKey::ArrowDown, KeyCode::ArrowDown),
            Mods::NONE,
            None,
        );
        let next = app.chrome.setup().keys.picked(&app.chrome.key_lines());
        assert_eq!(next, first.map(|first| first + 1));
    }
}
