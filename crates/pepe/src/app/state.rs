//! Состояние приложения: поля `App`, его создание и общие вопросы к нему.

use std::{error::Error, path::PathBuf};

use softbuffer::Surface;
use winit::{event_loop::OwnedDisplayHandle, window::Window};

use crate::app::Proxy;
use crate::{
    chat::Talk,
    guard,
    paint::{self, Painter, Zone},
};
use guard::Guard;
use pepe_lib::config::settings;

/// Пустое поле ввода.
pub(crate) const EMPTY: paint::Input = paint::Input {
    text: "",
    caret: Some(0),
    selection: None,
};
pub(crate) type Outcome = Result<(), Box<dyn Error>>;

pub(crate) struct App {
    /// Компоненты. Стоят раньше окна: поток буфера обмена останавливается до закрытия дисплея и
    /// при панике.
    pub(crate) parts: super::Parts,
    pub(crate) painter: Painter,
    pub(crate) surface: Option<Surface<OwnedDisplayHandle, Window>>,
    pub(crate) proxy: Proxy,
    /// Череда паник, ошибка, с которой цикл событий завершается, и потоки, которые ждёт выход.
    pub(crate) fuse: crate::infra::guard::Fuse,
}

impl App {
    /// Окно с настройками `settings` из файла `file` (`None` - каталога настроек нет) и
    /// каталогом состояния `state` (`None` - состояние не пишется); `(base, label)` - окно
    /// просмотра ветки от `base`, если она есть.
    pub(super) fn new(
        settings: settings::Settings,
        file: Option<PathBuf>,
        state: Option<PathBuf>,
        proxy: Proxy,
        (base, label): (Option<String>, Option<String>),
    ) -> Self {
        let (zoom, review) = (settings.zoom, base.is_some());
        let mut app = App {
            parts: super::Parts::new(super::Kit {
                texts: Default::default(),
                panes: Default::default(),
                history: Default::default(),
                session: crate::session::state::Session::new(state, review),
                guard: Guard::default(),
                layout: crate::layout::Layout::new(zoom),
                blink: Default::default(),
                busy: Default::default(),
                notice: Default::default(),
                parse: Default::default(),
                diag: Default::default(),
                hints: Default::default(),
                nav: Default::default(),
                lsp: crate::lsp::language_servers::Servers::new(review),
                review: crate::vcs::Vcs::started(base, label),
                config: crate::config::Config::new(settings, file),
                need: Default::default(),
                setup: crate::chrome::setup::Setup::new(),
                popup: Default::default(),
                files: Default::default(),
                file_ops: Default::default(),
                disk: Default::default(),
                prompt: Default::default(),
                search: Default::default(),
                viewers: Default::default(),
                talk: Talk::new(),
                board: Default::default(),
                mouse: Default::default(),
                keymap: Default::default(),
                #[cfg(test)]
                probe: Default::default(),
                #[cfg(test)]
                echo: Default::default(),
                #[cfg(test)]
                tally: Default::default(),
            }),
            painter: Painter::new(),
            surface: None,
            proxy,
            fuse: Default::default(),
        };
        let settings = app.parts.config.settings();
        app.painter.set_theme(settings.theme);
        app.painter.set_keys(settings.keymap.labels());
        app.painter.set_code_zoom(settings.code_zoom());

        app
    }

    /// Указатель над самой вкладкой: в области редактора, и её не закрывают окошки поиска,
    /// всплывающий список, вопрос о файле или настройки.
    pub(crate) fn pane_free(&self) -> bool {
        self.parts.mouse.zone() == Zone::Pane
            && !self.parts.prompt.grepping()
            && !self.parts.prompt.listing_modal()
            && self.parts.popup.menu().is_none()
            && self.parts.disk.question().is_none()
            && !crate::frame::derive::setup_shown(&self.parts)
    }

    pub(crate) fn redraw(&self) {
        if let Some(surface) = &self.surface {
            surface.window().request_redraw();
        }
    }
}
