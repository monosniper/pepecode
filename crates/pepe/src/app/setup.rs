//! Экран настроек: строки с переключателями на месте редактора. Выбор записывается в файл
//! настроек и применяется сразу.

use std::{fs, io, thread};

use winit::keyboard::{Key, NamedKey};

use super::{App, Event, TUNING, pane, scale};
use crate::{paint, settings, syntax::Language, theme};

/// Строки экрана до модулей языков: тема, размер шрифта, автор строки.
const FIXED: usize = 3;
/// Строки после модулей языков: файл настроек и отчёт о подключениях.
const FILE: usize = FIXED + Language::MODULES.len();
const CONNECTORS: usize = FILE + 1;

impl App {
    /// Ctrl+запятая и кнопка в панели файлов: показывает экран настроек.
    pub(super) fn open_setup(&mut self) {
        self.setup = Some(self.setup.unwrap_or(0));
        self.focus(false);
        self.redraw();
    }

    /// Строки экрана настроек с нынешними значениями.
    pub(super) fn setup_rows(&self) -> Vec<String> {
        let switch = |on| if on { "вкл" } else { "выкл" };
        let now = &self.settings;
        let size = (now.zoom * paint::FONT_SIZE).round();
        let mut rows = vec![
            format!("Тема                 ‹ {} ›", now.theme_name),
            format!("Размер шрифта        ‹ {size} ›"),
            format!("Автор строки (blame) {}", switch(now.blame)),
        ];
        let languages = Language::MODULES.iter().zip(now.languages);
        rows.extend(languages.map(|(name, on)| format!("Язык {name:<16}{}", switch(on))));
        rows.push("Файл настроек: языковые серверы, GitLab, Claude, свои цвета…".into());
        rows.push("Подключения: git, GitHub, GitLab, ключи…".into());

        rows
    }

    /// Клавиша на экране настроек: стрелки вверх и вниз выбирают строку, влево и вправо меняют
    /// значение, Enter и пробел переключают или открывают, Escape закрывает экран.
    pub(super) fn setup_key(&mut self, key: &Key) {
        let Some(row) = self.setup else {
            return;
        };
        match key {
            Key::Named(NamedKey::Escape) => self.setup = None,
            Key::Named(NamedKey::ArrowDown) => self.setup = Some((row + 1).min(CONNECTORS)),
            Key::Named(NamedKey::ArrowUp) => self.setup = Some(row.saturating_sub(1)),
            Key::Named(NamedKey::ArrowLeft) => self.tune(row, -1),
            Key::Named(NamedKey::ArrowRight | NamedKey::Enter | NamedKey::Space) => {
                self.tune(row, 1)
            }
            _ => return,
        }
        self.redraw();
    }

    /// Щелчок на экране настроек выбирает строку под указателем и переключает её.
    pub(super) fn setup_click(&mut self) {
        let Some(surface) = &self.surface else {
            return;
        };
        let window = surface.window();
        let (height, scale) = (pane(window, self.split).height, scale(window, self.split));
        if let Some(row) =
            paint::menu_row(self.pointer.y, height, scale).filter(|&row| row <= CONNECTORS)
        {
            self.setup = Some(row);
            self.tune(row, 1);
            self.redraw();
        }
    }

    /// Меняет значение строки `row` на шаг `step` и записывает его в файл настроек.
    fn tune(&mut self, row: usize, step: isize) {
        // Прошлая запись ещё идёт: новая прочла бы файл без неё.
        if self.busy.contains(&TUNING) {
            return;
        }
        let now = &self.settings;
        let switch = |on: bool| if on { "off" } else { "on" }.to_owned();
        let (key, value) = match row {
            0 => {
                let names = theme::NAMES;
                let at = names
                    .iter()
                    .position(|name| *name == now.theme_name)
                    .unwrap_or(0);
                let next = (at as isize + step).rem_euclid(names.len() as isize) as usize;

                ("theme".to_owned(), names[next].to_owned())
            }
            1 => {
                let size = (now.zoom * paint::FONT_SIZE).round() + step as f32;

                (
                    "font_size".into(),
                    size.clamp(*settings::FONT_SIZES.start(), *settings::FONT_SIZES.end())
                        .to_string(),
                )
            }
            2 => ("blame".into(), switch(now.blame)),
            FILE => return self.open_settings(),
            CONNECTORS => {
                self.setup = None;

                return self.connectors();
            }
            _ => {
                let module = row - FIXED;

                (
                    format!("language.{}", Language::MODULES[module]),
                    switch(now.languages[module]),
                )
            }
        };
        let Some(path) = settings::path() else {
            return self.say("не найден каталог настроек: не задан HOME".into());
        };
        let proxy = self.proxy.clone();
        self.begin(TUNING);
        thread::spawn(move || {
            let text = match fs::read_to_string(&path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    Ok(settings::TEMPLATE.to_owned())
                }
                read => read,
            };
            let written = text.and_then(|text| {
                let text = settings::set(&text, &key, &value);
                path.parent().map_or(Ok(()), fs::create_dir_all)?;
                fs::write(&path, &text)?;

                Ok(text)
            });
            let written = written.map_err(|error| format!("настройки не записаны: {error}"));
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Tuned(written));
        });
    }

    /// Файл настроек записан: его текст применяется, открытая вкладка файла перечитывается.
    pub(super) fn tuned(&mut self, written: Result<String, String>) {
        match written {
            Ok(text) => {
                let (settings, problems) = settings::parse(&text);
                self.adopt(settings, problems);
                self.sync();
            }
            Err(error) => self.say(error),
        }
    }
}
