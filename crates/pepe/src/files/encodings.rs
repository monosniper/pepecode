//! Кодировка вкладки: меню у её имени в строке статуса, перечитать файл в другой кодировке
//! (`reread`, с правками - после вопроса), сохранить в другой (`save_in`: и ответ на вопрос
//! о знаке, которого нет в кодировке файла).

use std::path::PathBuf;

use pepe_core::{Buffer, Command, Encoding};

use crate::app::{App, Event, FileEvent};
use crate::chrome::menu::{Item, Kind, Menu};
use crate::files::save::stamp;
use crate::text::{Phrase, Text, t};
use crate::{chrome::modal, paint};

impl App {
    /// Щелчок по кодировке в строке статуса: меню "перечитать" и "сохранить" над ней.
    pub(crate) fn encoding_menu(&mut self) {
        let Some(path) = self.tabs.shown_path().map(PathBuf::from) else {
            return;
        };
        let rows = [Text::RereadInEncoding, Text::SaveInEncoding]
            .map(|text| Item::plain(t(text), ""))
            .into();
        self.status_menu(Menu::new((0.0, 0.0), rows, Kind::Encoding(path)));
    }

    /// Строка меню кодировки: список кодировок, в которые файл `path` перечитывается
    /// (`reread`) или сохраняется; нынешняя выбрана и отмечена галочкой.
    pub(crate) fn encodings_menu(&mut self, path: PathBuf, reread: bool) {
        let Some(index) = self.tabs.index_of(&path) else {
            return;
        };
        let mut now = self.tabs[index].buffer().encoding();
        let list: Vec<Encoding> = match reread {
            true => {
                now = now.without_bom();
                Encoding::readable().collect()
            }
            false => Encoding::writable().collect(),
        };
        let rows = (list.iter())
            .map(|&encoding| Item {
                sign: (encoding == now).then_some(paint::Sign::Icon(paint::Icon::Check)),
                ..Item::plain(encoding.name(), "")
            })
            .collect();
        let picked = list.iter().position(|&encoding| encoding == now);
        let mut menu = Menu::new((0.0, 0.0), rows, Kind::Encodings { path, reread, list });
        menu.picked = picked.unwrap_or(0);
        menu.scroll.show(menu.picked, crate::chrome::menu::FEW);
        self.status_menu(menu);
    }

    /// Открывает меню `menu` над кодировкой в строке статуса.
    fn status_menu(&mut self, menu: Menu) {
        let Some(item) = self.painter.hits().find(paint::Target::Encoding) else {
            return;
        };
        let at = (
            f64::from(item.rect.left),
            f64::from(item.rect.top) + self.line_px(),
        );
        self.show_menu(Menu {
            at,
            window: true,
            ..menu
        });
    }

    /// Выбрано "перечитать файл `path` в кодировке `encoding`": с правками - вопрос.
    pub(crate) fn reread_in(&mut self, path: PathBuf, encoding: Encoding) {
        let Some(index) = self.tabs.index_of(&path) else {
            return;
        };
        match self.tabs[index].is_dirty() {
            true => self.ask_reread(path, encoding),
            false => self.reread(path, encoding),
        }
    }

    /// Перечитывает файл `path` с диска в кодировке `encoding`: текст вкладки заменяется,
    /// правки пропадают. Байты, которые в ней не читаются, - отказ, вкладка остаётся как была.
    pub(crate) fn reread(&mut self, path: PathBuf, encoding: Encoding) {
        let Some(index) = self.tabs.index_of(&path) else {
            return;
        };
        let (state, proxy) = (self.tabs[index].state(), self.proxy.clone());
        proxy.spawn(move || {
            let read = crate::infra::util::regular(&path, crate::infra::util::WHOLE)
                .and_then(|()| Buffer::open_in(&path, Some(encoding)))
                .map_err(|error| format!("{}: {error}", path.display()))
                .and_then(|buffer| match buffer.encoding().without_bom() == encoding {
                    true => Ok(buffer),
                    false => Err(Phrase::NotReadIn {
                        path: &path.display(),
                        encoding: &encoding.name(),
                    }
                    .to_string()),
                });
            Event::File(FileEvent::Restored(read, state, stamp(&path)))
        });
    }

    /// Сохраняет файл `path` в кодировке `encoding`: пункт меню кодировки и ответ на вопрос
    /// о знаке, которого нет в кодировке файла.
    pub(crate) fn save_in(&mut self, path: PathBuf, encoding: Encoding) {
        let Some(index) = self.tabs.index_of(&path) else {
            return;
        };
        self.tabs[index].apply(Command::Encode(encoding));
        self.save_files(vec![path]);
        self.redraw();
    }

    /// Запись файла `path` отказалась: знака `sign` нет в кодировке файла.
    pub(crate) fn unencodable(&mut self, path: PathBuf, sign: char) {
        let Some(index) = self.tabs.index_of(&path) else {
            return;
        };
        let encoding = self.tabs[index].buffer().encoding();
        self.ask_unencodable(modal::Unencodable {
            path,
            sign,
            encoding,
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{fs, time::Duration};

    use super::*;

    /// Текст, кодировку которого `chardetng` узнаёт по байтам.
    pub(crate) const SAMPLE: &str = "Съешь же ещё этих мягких французских булок";

    fn cp1251() -> Encoding {
        Encoding::named("windows-1251").unwrap()
    }

    /// Окно с вкладкой файла `name` с байтами `bytes` во временной папке.
    fn with_file(
        name: &str,
        bytes: &[u8],
    ) -> (
        crate::infra::util::TempDir,
        App,
        std::sync::mpsc::Receiver<Event>,
    ) {
        let dir = crate::infra::util::TempDir::new("encodings");
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        let (mut app, events) = crate::app::tests::headless();
        app.tabs
            .push(pepe_core::Editor::new(Buffer::open(&path).unwrap()));

        (dir, app, events)
    }

    /// Ждёт события записи и отдаёт итог окну.
    fn take_saved(app: &mut App, events: &std::sync::mpsc::Receiver<Event>) {
        loop {
            match events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::File(FileEvent::Saved(saved)) => {
                    let failure = app.saved(saved);
                    app.guard.saved(failure, app.tabs.any_dirty());
                    return;
                }
                Event::File(FileEvent::StampRead(path, stamp)) => {
                    app.file_ops.stamp_read(path, stamp)
                }
                _ => {}
            }
        }
    }

    /// Байты текста `text` в кодировке `encoding`.
    pub(crate) fn encoded(text: &str, encoding: Encoding) -> Vec<u8> {
        let dir = crate::infra::util::TempDir::new("encoded");
        let path = dir.join("text");
        fs::write(&path, text).unwrap();
        let mut editor = pepe_core::Editor::new(Buffer::open(&path).unwrap());
        editor.apply(Command::Encode(encoding));
        let mut bytes = Vec::new();
        editor.snapshot().write_to(&mut bytes).unwrap();

        bytes
    }

    #[test]
    fn sign_outside_the_encoding_asks_and_utf8_saves_it() {
        let text = SAMPLE;
        let bytes = encoded(text, cp1251());
        let (dir, mut app, events) = with_file("a.txt", &bytes);
        let path = dir.join("a.txt");
        assert_eq!(app.tabs[0].buffer().encoding(), cp1251());
        app.tabs[0].apply(Command::Type("✓".into()));
        app.save_files(vec![path.clone()]);
        take_saved(&mut app, &events);
        assert_eq!(fs::read(&path).unwrap(), bytes, "файл не тронут");
        assert!(app.tabs[0].is_dirty());
        let title = app.modal_view().map(|view| view.title);
        assert_eq!(title.as_deref(), Some("Знака \"✓\" нет в windows-1251"));
        app.save_in(path.clone(), Encoding::UTF8);
        take_saved(&mut app, &events);
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("✓{text}"));
        assert!(!app.tabs[0].is_dirty());
    }

    /// Ждёт перечитанный текст и отдаёт его окну; отказ - текстом.
    fn take_reread(app: &mut App, events: &std::sync::mpsc::Receiver<Event>) -> Option<String> {
        loop {
            match events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::File(FileEvent::Restored(Ok(buffer), state, stamp)) => {
                    app.reloaded(buffer, state, stamp, true);
                    return None;
                }
                Event::File(FileEvent::Restored(Err(error), ..)) => return Some(error),
                _ => {}
            }
        }
    }

    #[test]
    fn reread_asks_about_edits_and_takes_the_file_in_the_chosen_encoding() {
        let text = SAMPLE;
        let bytes = encoded(text, cp1251());
        let (dir, mut app, events) = with_file("a.txt", &bytes);
        let path = dir.join("a.txt");
        let koi8 = Encoding::named("KOI8-R").unwrap();
        app.tabs[0].apply(Command::Type("!".into()));
        app.reread_in(path.clone(), koi8);
        let title = app.modal_view().map(|view| view.title);
        assert_eq!(title.as_deref(), Some("Перечитать в KOI8-R?"));
        app.reread(path.clone(), koi8);
        assert_eq!(take_reread(&mut app, &events), None);
        let buffer = app.tabs[0].buffer();
        let line = buffer.line(0, 0..buffer.line_len(0)).into_owned();
        assert_eq!(buffer.encoding(), koi8);
        assert_eq!(pepe_core::decode(&bytes, Some(koi8)).unwrap().0, line);
        assert!(!app.tabs[0].is_dirty());
        app.reread_in(path.clone(), Encoding::UTF8);
        let refused = take_reread(&mut app, &events).unwrap();
        assert!(refused.ends_with("не читается в UTF-8"), "{refused}");
        assert_eq!(app.tabs[0].buffer().encoding(), koi8);
    }
}
