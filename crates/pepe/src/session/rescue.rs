//! Аварийное сохранение в окне: правки вкладок при панике - в каталог восстановления проекта,
//! при открытии проекта - вопрос о найденном, восстановление вкладками с несохранённым текстом.

use std::path::PathBuf;

use crate::app::{Fx, Keep, Reply};
use crate::chrome::{
    popup::modal::RESTORE,
    popup::{Popup, msg::PopupMsg},
};
use crate::editor::texts::msg::{How, TextsMsg};
use crate::paint::Focus;
use crate::session::{
    menu::Asked,
    msg::{Rescue, SessionMsg},
    state::Session,
};
use pepe_lib::session::rescue_files::{self, RescuedFile};

/// Поток поиска сохранённого после сбоя.
const RESCUE_THREAD: &str = "поиск спасённого";
/// Поток удаления файлов восстановления.
const FORGET_THREAD: &str = "восстановление";

impl Session {
    /// Каталог восстановления открытого проекта.
    pub(crate) fn rescue_dir(&self) -> Option<PathBuf> {
        let state = (self.state.as_ref()).filter(|_| !self.root.as_os_str().is_empty())?;
        let name = pepe_lib::session::projects::session_name(&self.root);

        Some(state.join("recovery").join(name))
    }

    /// Ищет своим потоком сохранённое после сбоя для открытого проекта; поток упал - ничего не
    /// найдено.
    pub(super) fn recall_rescued(&self, fx: &mut Fx<super::state::Session>) {
        let Some(dir) = self.rescue_dir() else {
            return;
        };
        let root = self.root.clone();
        let lost = SessionMsg::Rescue(Rescue::Found(root.clone(), Vec::new()));
        let job = move || SessionMsg::Rescue(Rescue::Found(root, rescue_files::read(&dir)));
        fx.background(RESCUE_THREAD, job, lost);
    }

    /// Сохранённое после сбоя: найденное для проекта `root` - вопрос, восстановить или
    /// отбросить; выбранное восстановить - текстом каждому файлу раньше его чтения, не открытые
    /// открываются без истории (файлы восстановления остаются до записи файла); отброшенное и
    /// записанное - забыть.
    pub(super) fn rescued(&mut self, message: Rescue, fx: &mut Fx<super::state::Session>) {
        match message {
            Rescue::Found(root, found) => {
                if root == self.root && !found.is_empty() {
                    let (ticket, asker) = fx.ask::<Popup>();
                    let question = Box::new(crate::chrome::popup::modal::rescued(&found));
                    self.asked.wait(ticket, Asked::Rescued(found));
                    let focus = Focus::Button(RESTORE);
                    fx.to(PopupMsg::Ask {
                        question,
                        focus,
                        asker,
                    });
                }
            }
            Rescue::Restore(found) => {
                for RescuedFile { path, text } in found {
                    let open = self.dirty.contains_key(&path);
                    fx.to(TextsMsg::Rescued {
                        path: path.clone(),
                        text,
                    });
                    if !open {
                        let how = How {
                            skip_history: true,
                            ..How::default()
                        };
                        fx.to(TextsMsg::Open {
                            path,
                            at: None,
                            how,
                        });
                    }
                }
            }
            Rescue::Discard => {
                if let Some(dir) = self.rescue_dir() {
                    forget(move || rescue_files::forget_all(&dir), fx);
                }
            }
            Rescue::Saved(paths) => {
                if let Some(dir) = self.rescue_dir().filter(|_| !paths.is_empty()) {
                    forget(move || rescue_files::forget(&dir, &paths), fx);
                }
            }
        }
    }
}

/// Поток удаления файлов восстановления `job`: ответа нет; упал - отказ `Saved` без путей, то
/// есть ничего.
fn forget(job: impl FnOnce() + Send + 'static, fx: &mut Fx<Session>) {
    let job = move |reply: Reply<Session>| {
        job();
        reply.end();
    };
    let lost = SessionMsg::Rescue(Rescue::Saved(Vec::new()));
    fx.stream(FORGET_THREAD, job, lost, Keep::Detach);
}

#[cfg(test)]
mod tests {
    use super::*;
    use pepe_core::Command;

    #[test]
    fn panic_rescues_dirty_tabs_and_restore_brings_the_text_back() {
        let home = crate::infra::util::TempDir::new("rescue-app");
        let path = home.join("a.txt");
        std::fs::write(&path, "диск").unwrap();
        let (mut app, _events) = crate::app::tests::headless();
        crate::app::tests::add_tab(
            &mut app,
            pepe_core::Editor::new(pepe_core::Buffer::open(&path).unwrap()),
        );
        app.parts.session.state = Some(home.join("state"));
        app.send(crate::files::msg::FilesMsg::OpenProject(home.to_path_buf()));
        app.parts
            .texts
            .apply(app.parts.panes.get(0), Command::Insert("правка ".into()));
        assert!(app.boundary(|_| panic!("обработчик упал")));
        assert_eq!(
            crate::app::tests::notice(&app),
            Some(crate::infra::guard::NOTICE)
        );
        let dir = app.parts.session.rescue_dir().unwrap();
        let found = rescue_files::read(&dir);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].text, "правка диск");
        // Файл на диске не тронут.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "диск");

        // Вкладка с прочитанным с диска текстом получает восстановленный и остаётся
        // несохранённой.
        let fresh = pepe_core::Editor::new(pepe_core::Buffer::open(&path).unwrap());
        let path = app.parts.panes[0].to_owned();
        app.parts.texts.put(&path, fresh);
        app.project(crate::session::msg::SessionMsg::Rescue(Rescue::Restore(
            found,
        )));
        assert_eq!(crate::app::tests::text(&app), "правка диск");
        assert!(crate::app::tests::tab(&app, 0).is_dirty());
    }
}
