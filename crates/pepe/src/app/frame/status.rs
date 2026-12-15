//! Строка статуса кадра: подпись строки ввода, сообщение, фоновая работа, место в файле,
//! язык и сервер, кодировка и концы строк.

use crate::{
    app::{App, component::Has, screen},
    chat::Talk,
    chrome::notice::Notice,
    frame::status::StatusLine,
    paint::Tone,
    text::{CountNoun, Phrase, Text, t},
};

impl App {
    /// Тексты строки статуса. При строке ввода слева - только её подпись (поле рисуется
    /// следом), справа - фоновая работа.
    pub(crate) fn status_line(&self) -> StatusLine {
        if let Some(prompt) = self
            .parts
            .prompt
            .status_prompt(crate::frame::derive::setup_shown(&self.parts))
        {
            return StatusLine {
                text: format!("{}: ", prompt.ask.label()),
                ..StatusLine::default()
            };
        }
        let notice = self.status_notice();
        let link = (notice.as_ref()).is_some_and(|(text, _)| *text == crate::infra::guard::NOTICE);
        let mut line = StatusLine {
            text: Has::<Talk>::part(&self.parts)
                .permit_line()
                .unwrap_or_default(),
            notice,
            link,
            job: crate::frame::derive::job(&self.parts),
            ..StatusLine::default()
        };
        let Some(editor) = self.parts.texts.shown() else {
            return line;
        };
        let path = editor.buffer().path();
        let path = crate::infra::util::relative(
            path,
            (crate::app::component::Has::<crate::files::Files>::part(&self.parts))
                .tree()
                .root(),
        );
        let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
        line.path = parts.join(" / ");
        if let Some(position) = self.viewer_position(editor) {
            line.position = position;
            return line;
        }
        if editor.caret_count() > 1 {
            let carets = Phrase::Count(CountNoun::Carets, editor.caret_count());
            line.items.push(carets.to_string());
        } else if let Some((start, end)) = editor
            .selection()
            .filter(|_| self.parts.prompt.line().is_none())
        {
            let selected = Phrase::Selected {
                chars: editor.selected_len(),
                lines: end.line - start.line + 1,
            };
            line.items.push(selected.to_string());
        }
        if let Some((item, served)) = self.language_item() {
            line.served = served;
            line.items.push(item);
        }
        let ending = match editor.buffer().line_break() {
            "\r\n" => "CRLF",
            "\r" => "CR",
            _ => "LF",
        };
        let indent = match editor.indent_unit() {
            "\t" => t(Text::Tab).to_owned(),
            spaces => spaces.len().to_string(),
        };
        line.encoding = Some(line.items.len());
        line.items.push(editor.buffer().encoding().name());
        line.items.push(format!("{ending} · {indent}"));
        let cursor = editor.cursor();
        // Колонка - ячейка: таб до своей ячейки, широкий знак - две.
        let column = editor.cell_column(cursor);
        line.position = format!("{}:{}", cursor.line + 1, column + 1);

        line
    }

    /// Сообщение строки статуса: предупреждение о закрытии - от охраны записи, отказ записи -
    /// ошибкой.
    fn status_notice(&self) -> Option<(String, Tone)> {
        match (
            self.parts.guard.notice(),
            Has::<Notice>::part(&self.parts).get(),
            self.parts.guard.failure(),
        ) {
            (Some(warning), ..) => Some((warning.to_owned(), Tone::Plain)),
            (None, Some((notice, tone)), _) => Some((notice.to_owned(), tone)),
            (None, None, Some(failure)) => Some((failure.clone(), Tone::Error)),
            (None, None, None) => None,
        }
    }

    /// Место во вкладке без текста: страница PDF, размер и масштаб картинки.
    fn viewer_position(&self, editor: &pepe_core::Editor) -> Option<String> {
        if let Some(view) = self.parts.viewers.pdf(editor.buffer().path()) {
            let pages = view.document.pages.len();
            let page = Phrase::PageOf {
                page: view.current + 1,
                pages,
            };
            return Some(page.to_string());
        }
        if !editor.buffer().is_supported() {
            let view = self.parts.viewers.picture(editor.buffer().path());
            let percent = (screen(&self.surface))
                .and_then(|window| crate::frame::derive::zoom_spot(&self.parts, window))
                .map(|spot| spot.zoom.scale * 100.0);
            return Some(view.map_or(String::new(), |view| {
                let percent = percent.map_or(String::new(), |percent| format!(" · {percent:.0}%"));
                let video =
                    (view.video.as_ref()).map_or(String::new(), |info| format!(" · {info}"));
                let picture = &view.picture;
                format!("{}x{}{video}{percent}", picture.width, picture.height)
            }));
        }

        None
    }

    /// Язык показанной вкладки с её сервером и есть ли сервер.
    fn language_item(&self) -> Option<(String, bool)> {
        let language = crate::frame::derive::language(&self.parts, self.parts.panes.active())?;
        let servers = Has::<crate::lsp::language_servers::Servers>::part(&self.parts);
        let server = (servers.ready_command(language.module()))
            .and_then(|command| pepe_lib::lsp::server_name(command));
        let served = server.is_some();
        let item = match server {
            Some(server) => format!("{} · {server}", language.title()),
            None => language.title().to_owned(),
        };

        Some((item, served))
    }
}
