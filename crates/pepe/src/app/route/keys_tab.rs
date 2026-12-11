//! Маршрутизация к вкладке "Клавиши" экрана настроек: нажатие и щелчок - команде `Chrome`,
//! её шаг - записи файла настроек, окошку, буферу обмена, прокрутке.

use crate::chrome::notice::msg::NoticeMsg;
use crate::{
    app::{App, PasteTarget, command},
    chrome::{
        keys_commands::KeysStep,
        modal::{self, RESET_KEYS},
        settings_dialog::form_frame,
    },
    config::msg::ConfigMsg,
    editor::keys::CLIPBOARD_BUSY,
    frame::derive,
    keymap::{msg::Press, pressed::mods},
    paint::{self, Focus, KeySpot, KeysView},
};

impl App {
    /// Вид вкладки "Клавиши", если она показана.
    pub(crate) fn keys_view(&self) -> Option<KeysView> {
        let held = mods(self.parts.mouse.modifiers());

        self.parts
            .chrome
            .keys_view(held, self.parts.config.settings())
    }

    /// Нажатие `pressed` во вкладке "Клавиши"; `true` - взято, не взятое идёт обычным путём.
    pub(crate) fn keys_pressed(&mut self, pressed: &Press) -> bool {
        if !self.parts.chrome.keys_shown() {
            return false;
        }
        let page = self.keys_page();
        let now = std::sync::Arc::clone(self.parts.config.settings());
        let step = command!(self.chrome, |chrome, _| chrome
            .keys_press(pressed, page, &now));
        let taken = step != Some(KeysStep::Passed);
        self.keys_step(step.unwrap_or(KeysStep::Redraw));

        taken
    }

    /// Щелчок по месту `spot` вкладки.
    pub(crate) fn keys_click(&mut self, spot: KeySpot) {
        let now = std::sync::Arc::clone(self.parts.config.settings());
        let step = command!(self.chrome, |chrome, _| chrome.keys_click(spot, &now));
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
                self.send(ConfigMsg::Store(values));
                notice
                    .into_iter()
                    .for_each(|notice| self.send(NoticeMsg::Done(notice)));
                self.redraw();
            }
            KeysStep::AskResetAll(count) => {
                let (question, focus) = (modal::reset_keys(count), Focus::Button(1));
                let ask = crate::chrome::modal::Ask::ResetKeys;
                self.within(
                    |parts| &mut parts.popup,
                    |popup, fx| popup.ask(question, focus, ask, fx),
                );
            }
            KeysStep::Section(section) => self.open_setup(section),
            KeysStep::Close => self.close_setup(),
            KeysStep::Copy(cut, text) => self.keys_copy(cut, text),
            KeysStep::Paste if self.parts.board.busy() => {
                self.send(NoticeMsg::Show(CLIPBOARD_BUSY.into()))
            }
            KeysStep::Paste => drop(self.parts.board.ask_paste(PasteTarget::Keys)),
        }
    }

    /// Ctrl+C или Ctrl+X (`cut`) в поле поиска вкладки с выделенным `text`.
    fn keys_copy(&mut self, cut: bool, text: Option<String>) {
        if let (Some(text), true) = (text, self.parts.board.ready()) {
            self.parts.board.copy_selected(text);
            if cut {
                self.parts.chrome.keys_cut();
            }
        }
        self.redraw();
    }

    /// Ответ буфера обмена на вставку в поле поиска вкладки.
    pub(crate) fn keys_pasted(&mut self, text: Option<String>) {
        if let Some(text) = text
            && self.parts.chrome.keys_paste(&text)
        {
            self.redraw();
        }
    }

    /// Строк 32 в видимой части списка вкладки: страница PgUp и PgDn.
    fn keys_page(&mut self) -> usize {
        let (Some(view), Some(surface)) = (self.keys_view(), &self.surface) else {
            return 1;
        };
        let (area, scale) = form_frame(
            surface.window(),
            derive::scale(&self.parts, surface.window()),
        );
        let (_, visible) = self.painter.keys_extent(scale, &view, area);

        (visible / (paint::FORM_ROW * scale)).max(1.0) as usize
    }

    /// Кнопка `button` окошка "Сбросить все сочетания?": "Сбросить" удаляет строки `key.*`.
    pub(crate) fn keys_reset_all(&mut self, button: usize) {
        if button == RESET_KEYS {
            let values = (self.parts.chrome).keys_reset_all(self.parts.config.settings());
            self.send(ConfigMsg::Store(values));
        }
    }

    /// Окно потеряло фокус: запись прерывается.
    pub(crate) fn keys_unfocused(&mut self) {
        if self.parts.chrome.keys_unfocused() {
            self.redraw();
        }
    }

    /// Модификаторы сменились: идущая запись показывает зажатые.
    pub(crate) fn keys_held(&mut self) {
        if self.parts.chrome.keys_capturing() {
            self.redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::settings_dialog::{KEYS, keys::Line};
    use pepe_ui::keys::{Act, Mods};
    use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

    /// Нажатие клавиши `key` на месте `code` с модификаторами `mods` и набранным `text`: действие
    /// поля и списка вкладки - по раскладке по умолчанию.
    fn press(app: &mut App, (key, code): (Key, KeyCode), mods: Mods, text: Option<&str>) -> bool {
        let pressed = crate::keymap::pressed::Pressed {
            logical: key,
            physical: PhysicalKey::Code(code),
            text: text.map(Into::into),
            repeat: false,
            mods,
        };
        let stroke = pressed.stroke();
        let context = [pepe_ui::keys::Context::Prompt];
        let act =
            stroke.and_then(|stroke| crate::keymap::Bindings::default().find(stroke, &context));
        let press = Press {
            stroke,
            modifier: pressed.is_modifier(),
            text: text.map(Into::into),
            repeat: false,
            act,
        };

        app.keys_pressed(&press)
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
        let lines = app.parts.chrome.key_lines(app.parts.config.settings());

        lines
            .iter()
            .position(|line| line.act() == Some(act))
            .unwrap()
    }

    /// Вкладка "Клавиши": значения, отданные в запись файла настроек, - у `Config`.
    fn keys_tab() -> (App, std::sync::mpsc::Receiver<crate::app::Event>) {
        let (mut app, events) = crate::app::tests::with_tab("a.txt", "a");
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
        assert_eq!(
            app.parts
                .chrome
                .key_lines(app.parts.config.settings())
                .len(),
            2
        );
        // Enter - поверхность выбранной строки без записи, ещё Enter - запись на первой плашке.
        assert!(press(&mut app, enter(), Mods::NONE, None));
        let popup = app.parts.chrome.setup().keys.popup().copied().unwrap();
        assert_eq!(popup.act, Act::EditDuplicate);
        assert!(!app.parts.chrome.setup().keys.recording());
        press(&mut app, enter(), Mods::NONE, None);
        assert!(app.parts.chrome.setup().keys.recording());
        // Ctrl+W во время записи записывается, а не закрывает вкладку.
        assert!(press(
            &mut app,
            letter("w", KeyCode::KeyW),
            Mods::CTRL,
            None
        ));
        assert_eq!(app.parts.panes.len(), 1);
        assert!(app.parts.chrome.keys_shown());
        let view = app.keys_view().unwrap();
        let shown = view.popup.unwrap();
        assert_eq!(shown.main, Some(("Назначить".to_owned(), false)));
        // Повторный Enter назначает: строка `key.*` уходит в запись файла настроек.
        press(&mut app, enter(), Mods::NONE, None);
        assert_eq!(
            app.parts.config.pending().last(),
            Some(&("key.edit.duplicate".to_owned(), Some("Ctrl+W".to_owned())))
        );
        assert!(app.parts.chrome.setup().keys.popup().is_none());
        // Пустой поиск: Esc очищает, затем закрывает настройки.
        press(&mut app, escape(), Mods::NONE, None);
        assert!(
            app.parts.chrome.setup().keys.field().text.is_empty() && app.parts.chrome.keys_shown()
        );
        press(&mut app, escape(), Mods::NONE, None);
        assert!(app.parts.chrome.setup_place().is_none());
    }

    #[test]
    fn collision_offers_replace_and_writes_both_lines() {
        let (mut app, _events) = keys_tab();
        let at = line(&app, Act::CodeSignature);
        app.keys_click(KeySpot::Add(at));
        assert!(app.parts.chrome.setup().keys.recording());
        press(&mut app, letter("b", KeyCode::KeyB), Mods::CTRL, None);
        let popup = app.keys_view().unwrap().popup.unwrap();
        assert_eq!(popup.main, Some(("Заменить".to_owned(), false)));
        assert_eq!(
            popup.verdict.unwrap().text,
            "Уже у \"Перейти к определению\""
        );
        // Esc отменяет запись, второй - закрывает поверхность; запись в файл не идёт.
        press(&mut app, escape(), Mods::NONE, None);
        assert!(!app.parts.chrome.setup().keys.recording());
        assert!(app.parts.chrome.setup().keys.popup().is_some());
        press(&mut app, escape(), Mods::NONE, None);
        assert!(app.parts.chrome.setup().keys.popup().is_none());
        assert!(app.parts.config.pending().is_empty());
        // То же сочетание тому же действию - "Уже назначено", без основной кнопки.
        app.keys_click(KeySpot::Add(at));
        press(&mut app, letter("p", KeyCode::KeyP), Mods::CTRL, None);
        let popup = app.keys_view().unwrap().popup.unwrap();
        assert_eq!(popup.verdict.unwrap().text, "Уже назначено");
        assert_eq!(popup.main, None);
        // Потеря фокуса прерывает запись.
        app.keys_unfocused();
        assert!(!app.parts.chrome.setup().keys.recording());
        // "+", открывший поверхность, закрывает её повторным щелчком.
        app.keys_click(KeySpot::Add(at));
        assert!(app.parts.chrome.setup().keys.popup().is_none());
        app.keys_click(KeySpot::Add(at));
        press(&mut app, letter("b", KeyCode::KeyB), Mods::CTRL, None);
        app.keys_click(KeySpot::Confirm);
        let pending = &app.parts.config.pending();
        assert!(pending.contains(&("key.code.definition".to_owned(), Some("none".to_owned()))));
        assert!(pending.contains(&(
            "key.code.signature".to_owned(),
            Some("Ctrl+P, Ctrl+B".to_owned())
        )));
        assert_eq!(
            crate::app::tests::notice(&app),
            Some("Ctrl+B снято с \"Перейти к определению\"")
        );
    }

    #[test]
    fn search_by_press_finds_the_act_and_toggles_off() {
        let (mut app, _events) = keys_tab();
        app.keys_click(KeySpot::ByPress);
        assert!(app.parts.chrome.setup().keys.capturing());
        // Нажатие не выполняется: Ctrl+W не закрывает вкладку.
        press(&mut app, letter("w", KeyCode::KeyW), Mods::CTRL, None);
        assert_eq!(app.parts.panes.len(), 1);
        press(&mut app, letter("d", KeyCode::KeyD), Mods::CTRL, None);
        let acts: Vec<Act> = app
            .parts
            .chrome
            .key_lines(app.parts.config.settings())
            .iter()
            .filter_map(Line::act)
            .collect();
        assert_eq!(acts, [Act::EditDuplicate]);
        app.keys_click(KeySpot::ByPress);
        assert_eq!(app.parts.chrome.setup().keys.by_press(), None);
        app.keys_click(KeySpot::ByPress);
        press(&mut app, escape(), Mods::NONE, None);
        assert_eq!(app.parts.chrome.setup().keys.by_press(), None);
        assert!(app.parts.chrome.keys_shown());
    }

    #[test]
    fn reset_removes_the_line_and_reset_all_asks_first() {
        let (mut app, _events) = keys_tab();
        let text = "key.edit.duplicate = Alt+D\nkey.find.file = Ctrl+P\n";
        crate::app::tests::settings_on_disk(&mut app, text);
        let at = line(&app, Act::EditDuplicate);
        app.keys_click(KeySpot::Reset(at));
        assert_eq!(
            app.parts.config.pending().last(),
            Some(&("key.edit.duplicate".to_owned(), None))
        );
        app.keys_click(KeySpot::ResetAll);
        assert!(crate::app::tests::modal(&app).is_some());
        crate::app::tests::modal_press(&mut app, paint::ModalSpot::Button(RESET_KEYS));
        let pending = &app.parts.config.pending();
        assert!(pending.contains(&("key.find.file".to_owned(), None)));
        // Крестик плашки снимает сочетание.
        let at = line(&app, Act::EditRedo);
        app.keys_click(KeySpot::Remove(at, 1));
        assert_eq!(
            app.parts.config.pending().last(),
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
            app.parts.chrome.setup_place().map(|(section, _)| section),
            Some(KEYS + 1)
        );
        app.open_setup(KEYS);
        // Ctrl+, не берёт вкладка: оно идёт обычным путём и закрывает настройки.
        let comma = letter(",", KeyCode::Comma);
        assert!(!press(&mut app, comma, Mods::CTRL, None));
        // Стрелка вниз выбирает следующую строку.
        let first = app
            .parts
            .chrome
            .setup()
            .keys
            .picked(&app.parts.chrome.key_lines(app.parts.config.settings()));
        press(
            &mut app,
            named(NamedKey::ArrowDown, KeyCode::ArrowDown),
            Mods::NONE,
            None,
        );
        let next = app
            .parts
            .chrome
            .setup()
            .keys
            .picked(&app.parts.chrome.key_lines(app.parts.config.settings()));
        assert_eq!(next, first.map(|first| first + 1));
    }
}
