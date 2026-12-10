//! Обвязка окна: меню, модальные окошки, нехватка программ, кнопки-переключатели, строка статуса, настройки, стартовый экран, фоновая работа.

use winit::event_loop::ActiveEventLoop;

use crate::app::{App, ChromeEvent};
use crate::files::save_and_close::AfterSave;
pub(crate) mod busy;
pub(crate) mod menu;
pub(crate) mod modal;
pub(crate) mod need;
pub(crate) mod settings;
pub(crate) mod settings_dialog;
mod state;
pub(crate) mod status;
pub(crate) mod toggle_buttons;

pub(crate) use state::Chrome;

impl App {
    /// Событие обвязки окна: вставка, настройки, окружение, значок, места, ошибки потоков.
    pub(crate) fn on_chrome(&mut self, event: ChromeEvent, event_loop: &ActiveEventLoop) {
        match event {
            ChromeEvent::PasteReply(pasted) => self.pasted(pasted),
            ChromeEvent::SettingsWritten(written) => {
                self.settings_written(written);
                if let Some(only) = self.chrome.take_save_after() {
                    self.follow(AfterSave::Save(only), event_loop);
                }
            }
            ChromeEvent::ConnectionsReport(report) => {
                self.chrome.connections_reported(&report);
                self.redraw();
            }
            ChromeEvent::EnvironmentChecked(needs) => self.environment_checked(needs),
            ChromeEvent::Installed(lack, again, installed) => {
                self.installed(lack, again, installed);
            }
            ChromeEvent::Favicon(picture) => {
                self.painter.favicon(picture);
                self.redraw();
            }
            ChromeEvent::PlaceLines(id, lines) => {
                if self.chrome.place_lines(id, lines) {
                    self.redraw();
                }
            }
            ChromeEvent::Failed(message) => self.fail(message),
            ChromeEvent::ThreadPanicked(thread) => {
                log!("паника фонового потока {thread}");
                self.fail(crate::infra::guard::NOTICE.into());
            }
        }
    }
}
