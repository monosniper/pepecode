//! Состояние приложения: поля `App`, его создание и общие вопросы к нему.

use std::{
    error::Error,
    path::{Path, PathBuf},
};

use pepe_core::Cursor;
use softbuffer::Surface;
use winit::{event_loop::OwnedDisplayHandle, window::Window};

use crate::app::{Proxy, component::Slot};
use crate::{
    chat::chats,
    chrome::settings,
    editor::layout,
    files::save_and_close,
    paint::{self, Painter, Zone},
};
use layout::Split;
use save_and_close::Guard;

/// Пустое поле ввода.
pub(crate) const EMPTY: paint::Input = paint::Input {
    text: "",
    caret: Some(0),
    selection: None,
};
/// Ширина панели файлов при запуске и наименьшая, до которой её можно сузить.
pub(crate) const PANEL_WIDTH: f32 = 272.0;
/// Ширина колонки авторов строк в пикселях до масштабирования.
const BLAME: f32 = 160.0;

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
    pub(crate) split: Split,
    pub(crate) proxy: Proxy,
    /// Череда паник, ошибка, с которой цикл событий завершается, и потоки, которые ждёт выход.
    pub(crate) fuse: crate::infra::guard::Fuse,
}

impl App {
    pub(super) fn new(settings: settings::Settings, proxy: Proxy) -> Self {
        let chrome = crate::chrome::Chrome::new(settings.clone());
        let mut app = App {
            parts: super::Parts {
                texts: Slot::new(Default::default()),
                panes: Slot::new(Default::default()),
                history: Slot::new(Default::default()),
                session: Slot::new(Default::default()),
                guard: Slot::new(Guard::default()),
                blink: Slot::new(Default::default()),
                busy: Slot::new(Default::default()),
                notice: Slot::new(Default::default()),
                lang: Slot::new(crate::lang::Lang::new(
                    crate::lang::text_analysis::highlighter(&proxy),
                    crate::lang::text_analysis::piece_colorer(&proxy),
                )),
                lsp: Slot::new(Default::default()),
                review: Slot::new(Default::default()),
                chrome: Slot::new(chrome),
                files: Slot::new(Default::default()),
                file_ops: Slot::new(Default::default()),
                disk: Slot::new(Default::default()),
                prompt: Slot::new(Default::default()),
                search: Slot::new(Default::default()),
                viewers: Slot::new(Default::default()),
                talk: Slot::new(chats::Talk::new(proxy.clone())),
                board: Slot::new(Default::default()),
                mouse: Slot::new(Default::default()),
                #[cfg(test)]
                probe: Slot::new(Default::default()),
                #[cfg(test)]
                echo: Slot::new(Default::default()),
                #[cfg(test)]
                tally: Slot::new(Default::default()),
            },
            painter: Painter::new(),
            surface: None,
            split: Split {
                #[cfg(test)]
                screen: None,
                panel: 0.0,
                project: false,
                tab_rows: 1,
                zoom: settings.zoom,
                blame: 0.0,
                blame_width: BLAME,
                preview: false,
                share: 0.5,
                viewer: false,
                crumbs: false,
                island: false,
                halves: None,
                other_rows: 1,
                other_viewer: false,
                other_crumbs: false,
            },
            proxy,
            fuse: Default::default(),
        };
        app.painter.set_theme(app.parts.chrome.settings().theme);
        app.painter
            .set_keys(app.parts.chrome.settings().keymap.labels());
        app.painter
            .set_code_zoom(app.parts.chrome.settings().code_zoom());

        app
    }

    /// Указатель над самой вкладкой: в области редактора, и её не закрывают окошки поиска,
    /// всплывающий список, вопрос о файле или настройки.
    pub(crate) fn pane_free(&self) -> bool {
        self.parts.mouse.zone() == Zone::Pane
            && !self.parts.prompt.grepping()
            && !self.parts.prompt.listing_modal()
            && self.parts.chrome.menu().is_none()
            && self.question().is_none()
            && !self.parts.chrome.setup_shown()
    }

    /// Закрывает вкладку файла `path`, если она без правок.
    pub(crate) fn drop_if_clean(&mut self, path: &Path) {
        if let Some(index) = self
            .parts
            .panes
            .index_of(path)
            .filter(|&index| !self.parts.texts[&self.parts.panes[index]].is_dirty())
        {
            self.remove_tab(index);
        }
    }

    /// Высота строки кода в пикселях при нынешнем масштабе; окна ещё нет - 20.
    pub(crate) fn line_px(&self) -> f64 {
        self.pane_frame()
            .map_or(20.0, |(_, scale)| paint::line_height(scale) as f64)
    }

    pub(crate) fn redraw(&self) {
        if let Some(surface) = &self.surface {
            surface.window().request_redraw();
        }
    }
}
