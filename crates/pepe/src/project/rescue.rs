//! Аварийное сохранение в окне: правки вкладок при панике - в каталог восстановления проекта,
//! при открытии проекта - вопрос о найденном, восстановление вкладками с несохранённым текстом.

use crate::app::ProjectEvent;
use std::path::{Path, PathBuf};

use pepe_core::{Command, Cursor};

use crate::app::{App, Event};
use crate::project::rescue_files::{self, RescuedFile};

impl App {
    /// Каталог восстановления открытого проекта.
    fn rescue_dir(&self) -> Option<PathBuf> {
        let home = self
            .session
            .rescue_home
            .as_ref()
            .filter(|_| self.files.has_project())?;

        Some(home.join(crate::project::session::session_name(
            self.files.tree().root(),
        )))
    }

    /// Текст вкладок с несохранёнными правками - в каталог восстановления: в UI-потоке, сразу
    /// после паники.
    pub(crate) fn rescue(&mut self) {
        let Some(dir) = self.rescue_dir() else {
            return;
        };
        let dirty = self.tabs.iter_mut().filter(|editor| editor.is_dirty());
        for editor in dirty.filter(|editor| editor.buffer().is_supported()) {
            let snapshot = editor.snapshot();
            match rescue_files::write(&dir, snapshot.path(), &snapshot.text()) {
                Ok(()) => log!(
                    "правки сохранены для восстановления: {}",
                    snapshot.path().display()
                ),
                Err(error) => log!("правки {} не сохранены: {error}", snapshot.path().display()),
            }
        }
    }

    /// Ищет в фоне сохранённое после сбоя для открытого проекта; оно приходит событием
    /// `RescueFound`.
    pub(crate) fn recall_rescued(&self) {
        let Some(dir) = self.rescue_dir() else {
            return;
        };
        let root = self.files.tree().root().to_owned();
        self.proxy.clone().spawn(move || {
            Event::Project(ProjectEvent::RescueFound(root, rescue_files::read(&dir)))
        });
    }

    /// Найдено сохранённое после сбоя: вопрос, восстановить или отбросить.
    pub(crate) fn rescue_found(&mut self, root: &Path, found: Vec<RescuedFile>) {
        if root == self.files.tree().root() && !found.is_empty() {
            self.ask_rescued(found);
        }
    }

    /// Открывает сохранённое вкладками с несохранённым текстом. Файлы восстановления остаются
    /// до записи файла.
    pub(crate) fn restore(&mut self, found: Vec<RescuedFile>) {
        for RescuedFile { path, text } in found {
            self.session.rescued.insert(path.clone(), text);
            match self.tabs.index_of(&path) {
                Some(index) => self.put_rescued(index),
                None => self.open_file(path),
            }
        }
    }

    /// Вкладка `index` открыта: ждущий её восстановленный текст встаёт вместо прочитанного.
    pub(crate) fn put_rescued(&mut self, index: usize) {
        let editor = &mut self.tabs[index];
        let Some(text) = self.session.rescued.remove(editor.buffer().path()) else {
            return;
        };
        if !editor.buffer().is_supported() {
            return;
        }
        editor.apply(Command::SelectAll);
        editor.apply(Command::Insert(text));
        let start = Cursor { line: 0, column: 0 };
        editor.apply(Command::Place {
            cursor: start,
            select: false,
        });
        self.text_changed(index);
        self.redraw();
    }

    /// Щелчок по сообщению о внутренней ошибке: журнал открывается вкладкой.
    pub(crate) fn open_log(&mut self) {
        if let Some(state) = crate::platform::state() {
            self.open_file(state.join("pepe.log"));
        }
    }

    /// Сохранённое после сбоя отброшено: каталог восстановления проекта убирается в фоне.
    pub(crate) fn discard_rescued(&self) {
        if let Some(dir) = self.rescue_dir() {
            crate::infra::guard::spawn("восстановление", move || {
                rescue_files::forget_all(&dir)
            });
        }
    }

    /// Файлы `paths` записаны: их сохранённое после сбоя больше не нужно.
    pub(crate) fn forget_rescued(&self, paths: Vec<PathBuf>) {
        if let Some(dir) = self.rescue_dir().filter(|_| !paths.is_empty()) {
            crate::infra::guard::spawn("восстановление", move || {
                rescue_files::forget(&dir, &paths)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_rescues_dirty_tabs_and_restore_brings_the_text_back() {
        let home = crate::infra::util::TempDir::new("rescue-app");
        let path = home.join("a.txt");
        std::fs::write(&path, "диск").unwrap();
        let (mut app, _events) = crate::app::tests::headless();
        app.tabs.push(pepe_core::Editor::new(
            pepe_core::Buffer::open(&path).unwrap(),
        ));
        app.session.rescue_home = Some(home.join("recovery"));
        app.files.open_project(home.to_path_buf());
        app.tabs[0].apply(Command::Insert("правка ".into()));
        assert!(app.boundary(|_| panic!("обработчик упал")));
        assert_eq!(app.notice.as_deref(), Some(crate::infra::guard::NOTICE));
        let dir = app.rescue_dir().unwrap();
        let found = rescue_files::read(&dir);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text, "правка диск");
        // Файл на диске не тронут.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "диск");

        // Вкладка с прочитанным с диска текстом получает восстановленный и остаётся
        // несохранённой.
        app.tabs[0] = pepe_core::Editor::new(pepe_core::Buffer::open(&path).unwrap());
        app.restore(found);
        assert_eq!(crate::app::tests::text(&app), "правка диск");
        assert!(app.tabs[0].is_dirty());
        assert!(app.session.rescued.is_empty());
    }
}
