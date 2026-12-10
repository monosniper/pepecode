//! Маршрутизация к строке статуса и кнопкам-переключателям.

use crate::{
    app::App,
    chrome::{
        status::{BackgroundWork, PanelHead, StatusLine, server_name},
        toggle_buttons::{OpenOverlay, Source, closes, source_under},
    },
    paint::{Target, Tone, Zone},
    search::prompt::{Prompt, PromptKind},
    text::{CountNoun, Phrase, Text, t},
};

impl App {
    /// Высота шапки панели файлов: без проекта шапки нет.
    pub(crate) fn head_height(&self, scale: f32) -> usize {
        match self.files.has_project() {
            true => crate::paint::footer_height(scale),
            false => 0,
        }
    }

    /// Шапка панели файлов: дерево проекта и, в окне просмотра, изменённые файлы; над списком
    /// найденного - дерево и список. Кнопка нового файла - над деревом проекта. Без проекта
    /// шапки нет.
    pub(crate) fn head(&self) -> PanelHead {
        if !self.files.has_project() {
            return PanelHead::default();
        }
        let files = (t(Text::Files).to_owned(), None);
        let reviewed = self.review.label().is_some() && self.review.base().is_some();
        let second = match reviewed {
            true => (
                t(Text::Changes).to_owned(),
                Some(self.review.reviewed_files()),
            ),
            false => (t(Text::List).to_owned(), Some(self.find.hits().len())),
        };
        let segments = match reviewed || self.find.listing() {
            true => vec![files, second],
            false => vec![files],
        };

        PanelHead {
            segments,
            on: usize::from(self.find.listing()),
            add: !reviewed && !self.find.listing(),
        }
    }

    /// Строка ввода на месте строки статуса: все, кроме окошек поиска в файле, по проекту,
    /// файлов и символов и поля имени в дереве.
    pub(crate) fn status_prompt(&self) -> Option<&Prompt> {
        let modal = self.find.asking(&[
            PromptKind::Grep,
            PromptKind::Find,
            PromptKind::File,
            PromptKind::Checkout,
            PromptKind::Branch,
        ]);
        // Имя нового и новое имя правятся в строке дерева.
        let tree = self.find.asking(&[PromptKind::Create, PromptKind::Rename]);

        // Значение настройки правится в поле на экране настроек.
        let inline = self.chrome.setup_shown() && self.find.asking(&[PromptKind::Gitlab]);

        self.find.prompt().filter(|_| !modal && !inline && !tree)
    }

    /// Идущая фоновая работа для строки статуса: подпись, проценты индексации и кадр кольца.
    pub(crate) fn job(&self) -> Option<(String, Option<u64>, usize)> {
        let (work, _) = self.busy.shown()?;
        let indexing = matches!(work, BackgroundWork::Indexing | BackgroundWork::Referencing);
        let percent = self.lsp.indexed().filter(|_| indexing);
        let turn = self.busy.spinner_frame().map_or(0, |(frame, _)| frame);

        Some((work.label().to_owned(), percent, turn))
    }

    /// Тексты строки статуса. При строке ввода слева - только её подпись (поле рисуется
    /// следом), справа - фоновая работа.
    pub(crate) fn status_line(&self) -> StatusLine {
        if let Some(prompt) = self.status_prompt() {
            return StatusLine {
                text: format!("{}: ", prompt.ask.label()),
                ..StatusLine::default()
            };
        }
        // Предупреждение о закрытии - от охраны записи, отказ записи - ошибкой.
        let notice = match (self.guard.notice(), &self.notice, self.guard.failure()) {
            (Some(warning), ..) => Some((warning.to_owned(), Tone::Plain)),
            (None, Some(notice), _) => Some((notice.clone(), self.tone)),
            (None, None, Some(failure)) => Some((failure.clone(), Tone::Error)),
            (None, None, None) => None,
        };
        let link = (notice.as_ref()).is_some_and(|(text, _)| *text == crate::infra::guard::NOTICE);
        let mut line = StatusLine {
            text: self.talk.permit_line().unwrap_or_default(),
            notice,
            link,
            job: self.job(),
            ..StatusLine::default()
        };
        let Some(editor) = self.tabs.shown() else {
            return line;
        };
        let path = editor.buffer().path();
        let path = crate::infra::util::relative(path, self.files.tree().root());
        let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
        line.path = parts.join(" / ");
        if let Some(view) = self.viewers.pdf(editor.buffer().path()) {
            let pages = view.document.pages.len();
            line.position = Phrase::PageOf {
                page: view.current + 1,
                pages,
            }
            .to_string();
            return line;
        }
        if !editor.buffer().is_supported() {
            let view = self.viewers.picture(editor.buffer().path());
            let percent = self.picture_zoom().map(|zoom| zoom.scale * 100.0);
            line.position = view.map_or(String::new(), |view| {
                let percent = percent.map_or(String::new(), |percent| format!(" · {percent:.0}%"));
                let video =
                    (view.video.as_ref()).map_or(String::new(), |info| format!(" · {info}"));
                let picture = &view.picture;
                format!("{}x{}{video}{percent}", picture.width, picture.height)
            });
            return line;
        }
        if editor.caret_count() > 1 {
            let carets = Phrase::Count(CountNoun::Carets, editor.caret_count());
            line.items.push(carets.to_string());
        } else if let Some((start, end)) =
            editor.selection().filter(|_| self.find.prompt().is_none())
        {
            let selected = Phrase::Selected {
                chars: editor.selected_len(),
                lines: end.line - start.line + 1,
            };
            line.items.push(selected.to_string());
        }
        if let Some(language) = self.language(self.tabs.active()) {
            let server = (self.lsp.ready_command(language.module()))
                .and_then(|command| server_name(command));
            line.served = server.is_some();
            line.items.push(match server {
                Some(server) => format!("{} · {server}", language.title()),
                None => language.title().to_owned(),
            });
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
}

impl App {
    /// Началась фоновая работа: её подпись стоит в строке статуса, пока не придёт её событие.
    pub(crate) fn begin(&mut self, work: BackgroundWork) {
        self.send(|app| &mut app.busy, crate::chrome::busy::Work::Start(work));
    }

    /// Показывает сообщение в строке статуса до следующего действия и пишет его в лог.
    pub(crate) fn show_notice(&mut self, notice: String) {
        self.notify(notice, Tone::Plain);
    }

    /// Сообщает об отказе или ошибке: красным со значком.
    pub(crate) fn fail(&mut self, notice: String) {
        self.notify(notice, Tone::Error);
    }

    /// Итог работы владельца: ошибка - в строку статуса, без неё - новый кадр.
    pub(crate) fn report(&mut self, failure: Option<String>) {
        match failure {
            Some(failure) => self.fail(failure),
            None => self.redraw(),
        }
    }

    /// Сообщает о сделанном: с галочкой.
    pub(crate) fn done(&mut self, notice: String) {
        self.notify(notice, Tone::Done);
    }

    pub(crate) fn notify(&mut self, notice: String, tone: Tone) {
        log!("сообщение: {notice}");
        (self.notice, self.tone) = (Some(notice), tone);
        self.redraw();
    }
}

impl App {
    /// Что открыто сейчас: меню, строка ввода или окошко, экран настроек, список в панели.
    pub(crate) fn opened_now(&self) -> Option<OpenOverlay> {
        match () {
            _ if let Some(menu) = self.chrome.menu() => match menu.completing() {
                true => Some(OpenOverlay::Completion),
                false => Some(OpenOverlay::Menu),
            },
            _ if let Some(prompt) = self.find.prompt() => Some(OpenOverlay::Prompt(prompt.ask)),
            _ if self.chrome.setup_shown() => Some(OpenOverlay::Setup),
            _ if self.find.listing() => Some(OpenOverlay::Listing),
            _ => None,
        }
    }

    /// Нажатие `act` по месту под указателем: если это место открыло то, что открыто сейчас,
    /// оно закрывается вместо нажатия; если нажатие что-то открыло - место запоминается.
    pub(crate) fn toggling(&mut self, act: impl FnOnce(&mut Self)) {
        self.toggling_from(source_under(self.mouse.hovered_target()), act);
    }

    /// Правая кнопка: меню вкладки, дерева, текста или недавнего проекта; повторное нажатие на то же место
    /// закрывает открытое им меню.
    pub(crate) fn right_press(&mut self) {
        match self.mouse.zone() {
            Zone::Tabs => self.toggling(Self::tab_menu),
            Zone::Panel => self.toggling(Self::tree_menu),
            Zone::Pane if crate::project::welcome::is_welcome(&self.files, &self.tabs) => {
                self.recent_menu()
            }
            Zone::Pane if !self.chrome.setup_shown() => {
                // Место в тексте не важно: повторное нажатие в текст закрывает меню.
                let source = (self.mouse.hovered_target() == Target::Text).then_some(Source::Text);
                self.toggling_from(source, Self::open_menu);
            }
            _ => {}
        }
    }

    /// `toggling` для нажатия на место `source`.
    pub(crate) fn toggling_from(&mut self, source: Option<Source>, act: impl FnOnce(&mut Self)) {
        let before = self.opened_now();
        if closes(self.chrome.opener(), source, before) {
            self.chrome.put_opener(None);
            if let Some(opened) = before {
                self.close_opened(opened);
            }
            return;
        }
        let opener = self.chrome.opener();
        act(self);
        let after = self.opened_now();
        // Открытое заменили тем же видом (другое меню): прежнее место забыто при замене.
        let replaced = self.chrome.opener() != opener;
        let opener = match (source, after) {
            (Some(source), Some(after)) if Some(after) != before || replaced => {
                Some((source, after))
            }
            (_, after) if after == before => self.chrome.opener(),
            _ => None,
        };
        self.chrome.put_opener(opener);
    }

    /// Закрывает открытое `opened`.
    pub(crate) fn close_opened(&mut self, opened: OpenOverlay) {
        match opened {
            OpenOverlay::Menu | OpenOverlay::Completion => self.close_menu(),
            OpenOverlay::Prompt(_) => self.dismiss(),
            OpenOverlay::Setup => self.close_setup(),
            OpenOverlay::Listing => self.close_listing(),
        }
        self.redraw();
    }
}
