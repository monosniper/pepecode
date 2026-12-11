//! Маршрутизация к просмотрщикам: выделение в предпросмотре.

use std::{path::PathBuf, time::Instant};

use crate::{
    app::App, chrome::notice::msg::NoticeMsg, paint::MarkdownSpot, text::Phrase,
    viewers::preview::Preview,
};

impl App {
    /// Выделение в предпросмотре показанной вкладки.
    pub(crate) fn preview_chosen(&self) -> Option<(MarkdownSpot, MarkdownSpot)> {
        let (path, from, to) = self.parts.viewers.preview_range()?;

        (Some(path.as_path()) == self.parts.panes.shown()).then_some((*from, *to))
    }

    /// Показан ли справа предпросмотр Markdown.
    pub(crate) fn markdown_shown(&self) -> bool {
        let known = self
            .parts
            .panes
            .shown()
            .and_then(|path| self.parts.viewers.previewed_of(path));

        matches!(
            known.and_then(|known| known.preview.as_ref()),
            Some(Preview::Markdown(_))
        )
    }

    /// Нажатие левой кнопки над предпросмотром Markdown: место под указателем, слово (второе
    /// нажатие подряд) или абзац (третье); с одиночного нажатия начинается протяжка. `false` -
    /// справа не Markdown.
    pub(crate) fn preview_press(&mut self) -> bool {
        let window = (self.parts.mouse.window().x, self.parts.mouse.window().y);
        let (true, Some(path)) = (
            self.markdown_shown(),
            self.parts.panes.shown().map(PathBuf::from),
        ) else {
            return false;
        };
        let Some(spot) = self.painter.markdown_spot(window) else {
            return false;
        };
        let link = match self.parts.mouse.hovered_target() {
            crate::paint::Target::Link(index) => {
                self.painter.link(index).map(|link| link.url.clone())
            }
            _ => None,
        };
        let clicks = self.parts.viewers.preview_clicks(spot, Instant::now());
        let (from, to) = match clicks {
            1 => (spot, spot),
            2 => self.painter.markdown_word(spot),
            _ => self.painter.markdown_paragraph(spot),
        };
        self.parts
            .viewers
            .preview_select((path, from, to), clicks, link);
        self.redraw();

        true
    }

    /// Указатель двинулся при протяжке в предпросмотре: конец выделения идёт за ним, ссылка под
    /// нажатием уже не откроется.
    pub(crate) fn preview_drag(&mut self) {
        if !self.parts.viewers.preview_dragging() {
            return;
        }
        let window = (self.parts.mouse.window().x, self.parts.mouse.window().y);
        let Some(spot) = self.painter.markdown_spot(window) else {
            return;
        };
        if self.parts.viewers.preview_drag_to(spot) {
            self.redraw();
        }
    }

    /// Кнопка отпущена: протяжка кончилась; нажатие на ссылке без протяжки открывает её.
    pub(crate) fn preview_release(&mut self) {
        if let Some(url) = self.parts.viewers.preview_released() {
            self.open_url(&url);
        }
    }

    /// Ссылка `url` открывается браузером, редактор её не ждёт.
    pub(crate) fn open_url(&mut self, url: &str) {
        match crate::platform::open(std::ffi::OsStr::new(url)) {
            Ok(()) => self.send(NoticeMsg::Show(Phrase::Opening(&url).to_string())),
            Err(error) => self.send(NoticeMsg::Fail(error)),
        }
    }

    /// Нажатие мимо предпросмотра снимает выделение в нём и забирает у него Ctrl+C.
    pub(crate) fn preview_leave(&mut self) {
        if self.parts.viewers.preview_leave() {
            self.redraw();
        }
    }

    /// Ctrl+C после нажатия в предпросмотре: выделенный в нём текст - в буфер обмена. `false` -
    /// Ctrl+C не о предпросмотре.
    pub(crate) fn preview_copy(&mut self) -> bool {
        if !self.parts.viewers.preview_focused() {
            return false;
        }
        let text = (self.preview_chosen()).map(|(from, to)| self.painter.markdown_text(from, to));
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            self.parts.board.copy(text);
        }

        true
    }
}
