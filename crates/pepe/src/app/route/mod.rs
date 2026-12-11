//! Маршрутизация событий фоновых потоков: группа события - её компоненту. Ответ, который
//! целиком касается одного компонента, обрабатывается под его границей паник.

mod edit;
mod file_moves;
mod file_ops;
mod grep;
mod hints;
mod keys;
mod menu;
mod pointer;
mod setup;
mod setup_rows;
mod status;
mod tabs;
mod text;
mod text_click;
mod tree;

use super::{App, ChromeEvent, ProjectEvent};
use crate::chrome::notice::msg::NoticeMsg;
use crate::session::msg::SessionMsg;

impl App {
    /// Событие проекта: выбор папки.
    pub(crate) fn on_project(&mut self, event: ProjectEvent) {
        match event {
            ProjectEvent::Chosen(chosen) => {
                let open = self.parts.files.has_project();
                self.project(SessionMsg::Chosen { chosen, open });
            }
        }
    }

    /// Событие обвязки окна: значок, шрифты, ошибки потоков.
    pub(crate) fn on_chrome(&mut self, event: ChromeEvent) {
        match event {
            ChromeEvent::Favicon(picture) => {
                self.painter.favicon(picture);
                self.redraw();
            }
            ChromeEvent::Fonts(fonts) => {
                self.painter.system_fonts(fonts);
                self.redraw();
            }
            ChromeEvent::Failed(message) => self.send(NoticeMsg::Fail(message)),
            ChromeEvent::ThreadPanicked(thread) => {
                log!("паника фонового потока {thread}");
                self.send(NoticeMsg::Fail(crate::infra::guard::NOTICE.into()));
            }
        }
    }
}
