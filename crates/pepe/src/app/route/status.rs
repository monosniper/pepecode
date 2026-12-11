//! Маршрутизация к строке статуса и кнопкам-переключателям.

use crate::{
    app::App,
    chrome::{
        status::{BackgroundWork, PanelHead},
        toggle_buttons::{OpenOverlay, Source, closes, source_under},
    },
    editor::{panes::msg::PanesMsg, texts::msg::TextsMsg},
    files::msg::FilesMsg,
    paint::WelcomeSpot,
    paint::{Target, Tone, Zone},
    project::welcome::Project,
    text::{Text, t},
};

impl App {
    /// Высота шапки панели файлов: без проекта шапки нет.
    pub(crate) fn head_height(&self, scale: f32) -> usize {
        match self.parts.files.has_project() {
            true => crate::paint::footer_height(scale),
            false => 0,
        }
    }

    /// Шапка панели файлов: дерево проекта и, в окне просмотра, изменённые файлы; над списком
    /// найденного - дерево и список. Кнопка нового файла - над деревом проекта. Без проекта
    /// шапки нет.
    pub(crate) fn head(&self) -> PanelHead {
        if !self.parts.files.has_project() {
            return PanelHead::default();
        }
        let files = (t(Text::Files).to_owned(), None);
        let reviewed = self.parts.review.label().is_some() && self.parts.review.base().is_some();
        let second = match reviewed {
            true => (
                t(Text::Changes).to_owned(),
                Some(self.parts.review.reviewed_files()),
            ),
            false => (
                t(Text::List).to_owned(),
                Some(self.parts.prompt.hits().len()),
            ),
        };
        let segments = match reviewed || self.parts.prompt.listing() {
            true => vec![files, second],
            false => vec![files],
        };

        PanelHead {
            segments,
            on: usize::from(self.parts.prompt.listing()),
            add: !reviewed && !self.parts.prompt.listing(),
        }
    }

    /// Идущая фоновая работа для строки статуса: подпись, проценты индексации и кадр кольца.
    pub(crate) fn job(&self) -> Option<(String, Option<u64>, usize)> {
        let (work, _) = self.parts.busy.shown()?;
        let indexing = matches!(work, BackgroundWork::Indexing | BackgroundWork::Referencing);
        let percent = self.parts.lsp.indexed().filter(|_| indexing);
        let turn = self
            .parts
            .busy
            .spinner_frame()
            .map_or(0, |(frame, _)| frame);

        Some((work.label().to_owned(), percent, turn))
    }
}

impl App {
    /// Началась фоновая работа: её подпись стоит в строке статуса, пока не придёт её событие.
    pub(crate) fn begin(&mut self, work: BackgroundWork) {
        self.send(crate::chrome::busy::msg::BusyMsg::Start(work));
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
        self.parts.notice.show(notice, tone);
        self.redraw();
    }
}

impl App {
    /// Что открыто сейчас: меню, строка ввода или окошко, экран настроек, список в панели.
    pub(crate) fn opened_now(&self) -> Option<OpenOverlay> {
        match () {
            _ if let (Some(menu), Some(opened)) =
                (self.parts.popup.menu(), self.parts.popup.opened()) =>
            {
                match menu.completing() {
                    true => Some(OpenOverlay::Completion(opened)),
                    false => Some(OpenOverlay::Menu(opened)),
                }
            }
            _ if let Some(prompt) = self.parts.prompt.line() => {
                Some(OpenOverlay::Prompt(prompt.ask))
            }
            _ if self.parts.chrome.setup_shown() => Some(OpenOverlay::Setup),
            _ if self.parts.prompt.listing() => Some(OpenOverlay::Listing),
            _ => None,
        }
    }

    /// Нажатие `act` по месту под указателем: если это место открыло то, что открыто сейчас,
    /// оно закрывается вместо нажатия; если нажатие что-то открыло - место запоминается.
    pub(crate) fn toggling(&mut self, act: impl FnOnce(&mut Self)) {
        self.toggling_from(source_under(self.parts.mouse.hovered_target()), act);
    }

    /// Правая кнопка: меню вкладки, дерева, текста или недавнего проекта; повторное нажатие на то же место
    /// закрывает открытое им меню.
    pub(crate) fn right_press(&mut self) {
        let window = (self.parts.mouse.window().x, self.parts.mouse.window().y);
        let hovered = self.parts.mouse.hovered_target();
        match self.parts.mouse.zone() {
            Zone::Tabs => self.toggling(|app| {
                if let Some(index) = app.parts.mouse.tab_under() {
                    app.focus(false);
                    app.send(PanesMsg::TabMenu { index, at: window });
                }
            }),
            Zone::Panel => self.toggling(|app| {
                if let Target::Row(row) = hovered
                    && !app.parts.prompt.listing()
                {
                    app.focus(true);
                    app.send(FilesMsg::Menu { row, at: window });
                }
            }),
            Zone::Pane
                if crate::project::welcome::is_welcome(&self.parts.files, &self.parts.panes) =>
            {
                if let Target::Welcome(WelcomeSpot::Recent(index) | WelcomeSpot::Forget(index)) =
                    hovered
                {
                    self.send(Project::RecentMenu { index, at: window });
                }
            }
            Zone::Pane if !self.parts.chrome.setup_shown() => {
                // Место в тексте не важно: повторное нажатие в текст закрывает меню.
                let source = (hovered == Target::Text).then_some(Source::Text);
                self.toggling_from(source, |app| {
                    app.focus(false);
                    let point = app.parts.mouse.at();
                    let (pointed, docs) = (app.pointed(point.y), app.docs_shown_raw());
                    let at = (point.x, point.y);
                    app.send(TextsMsg::ContextMenu { at, pointed, docs });
                });
            }
            _ => {}
        }
    }

    /// `toggling` для нажатия на место `source`.
    pub(crate) fn toggling_from(&mut self, source: Option<Source>, act: impl FnOnce(&mut Self)) {
        let before = self.opened_now();
        if closes(self.parts.chrome.opener(), source, before) {
            self.parts.chrome.put_opener(None);
            if let Some(opened) = before {
                self.close_opened(opened);
            }
            return;
        }
        let opener = self.parts.chrome.opener();
        act(self);
        let after = self.opened_now();
        // Открытое заменили тем же видом (другое меню): прежнее место забыто при замене.
        let replaced = self.parts.chrome.opener() != opener;
        let opener = match (source, after) {
            (Some(source), Some(after)) if Some(after) != before || replaced => {
                Some((source, after))
            }
            (_, after) if after == before => self.parts.chrome.opener(),
            _ => None,
        };
        self.parts.chrome.put_opener(opener);
    }

    /// Закрывает открытое `opened`.
    pub(crate) fn close_opened(&mut self, opened: OpenOverlay) {
        match opened {
            OpenOverlay::Menu(_) | OpenOverlay::Completion(_) => {
                self.send(crate::chrome::popup::msg::PopupMsg::Close)
            }
            OpenOverlay::Prompt(_) => self.dismiss(),
            OpenOverlay::Setup => self.close_setup(),
            OpenOverlay::Listing => self.close_listing(),
        }
        self.redraw();
    }
}
