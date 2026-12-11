//! Состояние приложения: поля `App`, его создание и общие вопросы к нему.

use std::{error::Error, path::PathBuf};

use pepe_core::Cursor;
use softbuffer::Surface;
use winit::{event_loop::OwnedDisplayHandle, window::Window};

use crate::app::Proxy;
use crate::{
    chat::Talk,
    config::settings,
    guard,
    paint::{self, Painter, Zone},
};
use guard::Guard;

/// Пустое поле ввода.
pub(crate) const EMPTY: paint::Input = paint::Input {
    text: "",
    caret: Some(0),
    selection: None,
};
pub(crate) type Outcome = Result<(), Box<dyn Error>>;
/// Файл, состояние текста, курсор и выделение: место, в которое просили вставить текст.
pub(crate) type Place = (PathBuf, u64, Cursor, Option<(Cursor, Cursor)>);

/// Кто просил вставку из буфера обмена.
#[derive(Debug, PartialEq)]
pub(crate) enum PasteTarget {
    /// Редактор: место, куда легла бы вставка.
    Editor(Place),
    /// Строка ввода с этим номером.
    Prompt(u64),
    /// Поле поиска вкладки "Клавиши".
    Keys,
}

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
    /// Окно с настройками `settings` из файла `file` (`None` - каталога настроек нет); `review` -
    /// окно просмотра ветки.
    pub(super) fn new(
        settings: settings::Settings,
        file: Option<PathBuf>,
        proxy: Proxy,
        review: bool,
    ) -> Self {
        let zoom = settings.zoom;
        let mut app = App {
            parts: super::Parts::new(super::Kit {
                texts: Default::default(),
                panes: Default::default(),
                history: Default::default(),
                session: Default::default(),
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
                review: Default::default(),
                config: crate::config::Config::new(settings, file),
                need: Default::default(),
                chrome: crate::chrome::Chrome::new(),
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
            && !self.parts.chrome.setup_shown()
    }

    pub(crate) fn redraw(&self) {
        if let Some(surface) = &self.surface {
            surface.window().request_redraw();
        }
    }
}
