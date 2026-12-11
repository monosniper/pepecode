//! Маршрутизация к вкладкам: открытие, показ, закрытие, порядок, прокрутка полосы.

use std::path::{Path, PathBuf};

use pepe_core::{Buffer, Editor};
use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    app::{App, Event, FileEvent},
    chat::chats::Claude,
    chrome::status::BackgroundWork,
    config::settings,
    editor::{
        layout::{layout, other_layout, scale},
        panes::msg::{Closing, PanesMsg},
        tabs::{Answer, create, read_frame, read_view, tab_row, tab_top},
        texts::msg::TextsMsg,
    },
    files::disk::save::stamp,
    paint,
    search::prompt::PromptKind,
    text::{Text, t},
    viewers::ViewKind,
};

impl App {
    /// Показывает файл во вкладке: открытый - сразу, иначе читает его в фоновом потоке,
    /// текст приходит событием `Loaded`.
    pub(crate) fn open_file(&mut self, path: PathBuf) {
        self.go(path, None);
    }

    /// Ctrl+запятая: файл настроек открывается вкладкой; если его нет, он создаётся с образцом.
    pub(crate) fn open_settings(&mut self) {
        match settings::path() {
            Some(path) => self.load(path, Some(settings::TEMPLATE.into())),
            None => self.fail(t(Text::NoSettingsDir).into()),
        }
    }

    /// Показывает файл во вкладке, читая его в фоновом потоке; несуществующий файл сначала
    /// создаётся с текстом `template`.
    pub(crate) fn load(&mut self, path: PathBuf, template: Option<String>) {
        self.parts.search.loaded(&path);
        if let Some(index) = self.parts.panes.index_of(&path) {
            return self.activate(index);
        }
        self.begin(BackgroundWork::Opening);
        let video = ViewKind::of(&path) == ViewKind::Video;
        if video {
            self.begin(BackgroundWork::ReadingVideoFrame);
        }
        let proxy = self.proxy.clone();
        let encoding = self.parts.disk.resumed_encoding(&path);
        crate::infra::guard::spawn("открытие файла", move || {
            let mut answer = Answer(Some((path.clone(), proxy.clone())));
            let created = template.map_or(Ok(()), |template| create(&path, &template));
            let known = stamp(&path);
            let loaded = created
                .and_then(|()| ViewKind::read(&path, encoding))
                .map_err(|error| (path.clone(), format!("{}: {error}", path.display())));
            // Отметка диска снята до чтения: изменение за время чтения будет замечено позже.
            let _ = proxy.send_event(Event::File(FileEvent::StampRead(path.clone(), known)));
            let read = loaded.is_ok();
            if read {
                read_view(&path, &proxy);
            }
            answer.send(loaded);
            // Кадр приходит после вкладки: она ждёт его с `View::Frame`.
            if video {
                read_frame(path, read, &proxy);
            }
        });
    }

    /// Файл вкладки картинки, видео, PDF или архива `path` изменился на диске: вид читается
    /// заново тем же путём, что при открытии.
    pub(crate) fn reread_view(&mut self, path: PathBuf) {
        let video = ViewKind::of(&path) == ViewKind::Video;
        if video {
            self.begin(BackgroundWork::ReadingVideoFrame);
        }
        let proxy = self.proxy.clone();
        crate::infra::guard::spawn("чтение вида", move || {
            let _ = proxy.send_event(Event::File(FileEvent::StampRead(
                path.clone(),
                stamp(&path),
            )));
            read_view(&path, &proxy);
            if video {
                read_frame(path, true, &proxy);
            }
        });
    }

    /// Файл `path` не открылся: место, ради которого его открывали, забыто, а чат, стенограмма
    /// которого это была, без вкладки не работает.
    pub(crate) fn not_loaded(&mut self, path: &Path, message: String) {
        self.parts.history.forget_target();
        self.parts.panes.forget_aside(path);
        self.parts.history.unskip(path);
        self.claude(Claude::TabClosed(path.to_owned()));
        self.fail(message);
    }

    /// Прочитанный файл встаёт новой вкладкой; файл, уже открытый за время чтения, не дублируется.
    /// Файл, с которого предпросмотр поиска ушёл за время чтения, отбрасывается.
    pub(crate) fn show(&mut self, buffer: Buffer) {
        let path = buffer.path();
        let peeked = self
            .parts
            .search
            .grep()
            .peek
            .as_ref()
            .and_then(|peek| peek.temporary.as_deref());
        let peeked = peeked == Some(path);
        if self.parts.search.loaded(path) && !peeked && self.parts.panes.index_of(path).is_none() {
            let path = path.to_owned();
            self.parts.lsp.close_file(&path);
            self.parts.lang.problems_closed(&path);
            self.rest();
            self.parts.lang.forget_file(&path);
            self.parts.viewers.forget(&path);
            self.parts.disk.forget(&path);
            return;
        }
        log!(
            "открыт {}{}",
            buffer.path().display(),
            if buffer.is_supported() {
                ""
            } else {
                " (не текст)"
            }
        );
        // Каталог файла отслеживается: изменения файла на диске сразу доходят до вкладки.
        if let Some(dir) = buffer.path().parent().map(Path::to_owned) {
            self.parts.files.watch(&dir);
        }
        let index = match self.parts.panes.index_of(buffer.path()) {
            Some(index) => index,
            None => self.open_tab(buffer),
        };
        self.shown_loaded(index);
    }

    /// Прочитанный файл `buffer` встаёт новой вкладкой: место прошлого открытия, разбор,
    /// авторы строк, изменённые строки, замечания, кадр видео. Номер вкладки.
    fn open_tab(&mut self, buffer: Buffer) -> usize {
        let at = self.parts.panes.open_tab(buffer.path().to_owned());
        self.parts.texts.add(Editor::new(buffer));
        self.recall_placement(at);
        self.text_changed(at);
        self.ask_blame(at);
        self.ask_diff(at);
        let path = self.parts.panes[at].to_owned();
        self.remap_problems(&path);
        if ViewKind::of(&path) == ViewKind::Video {
            self.parts.viewers.await_frame(path);
        }

        at
    }

    /// Файл вкладки `index` прочитан: сохранённое после сбоя, грамматика и сервер языка,
    /// показ, курсор на месте перехода, чат стенограммы, вкладка прошлого сеанса.
    fn shown_loaded(&mut self, index: usize) {
        let path = self.parts.panes[index].to_owned();
        self.project(crate::project::welcome::Project::Rescue(
            crate::project::rescue::Rescue::Take(path),
        ));
        // Первый открытый файл языка: нет грамматики - окошко нехватки; сервер запускается.
        if let Some(language) = self.language(index) {
            self.need_grammar(language);
            self.prepare_server(language);
        }
        // Переход по истории и вкладки сеанса в историю не пишутся.
        let path = self.parts.panes[index].to_owned();
        match self.parts.history.unskip(&path) {
            true => self.show_tab(index),
            false => self.activate(index),
        }
        self.place_caret_at_target();
        // Файл открыт ради предпросмотра поиска: встаёт на найденное.
        self.place_peek();
        let path = self.parts.panes[index].to_owned();
        let command = self.parts.config.settings().claude.clone();
        self.claude(Claude::ScriptShown(path, command));
        // Вкладки прошлого сеанса читаются в произвольном порядке: показанной остаётся та, что
        // была показана.
        if let Some(shown) = self.parts.panes.resumed_index() {
            self.show_tab(shown);
        }
        self.parts.panes.regroup();
        if !self.parts.busy.opening() {
            self.parts.panes.forget_resume();
        }
    }

    pub(crate) fn activate(&mut self, index: usize) {
        if index != self.parts.panes.active() {
            self.trace();
        }
        self.show_tab(index);
    }

    /// Пользователь выбрал вкладку `index` (Ctrl+Tab, щелчок, Ctrl+1/2, переход): она
    /// показывается, клавиши уходят редактору, раскладка следует за панелью.
    pub(crate) fn switch_tab(&mut self, index: usize) {
        self.focus(false);
        self.activate(index);
        self.arrange();
    }

    /// Показывает вкладку `index`, не записывая уход с прежней в историю переходов. Клавиши
    /// уходят в другую панель вместе с её рядами вкладок: прокрутка и число рядов каждой панели
    /// остаются при ней, раскладка - сразу по новой панели.
    pub(crate) fn show_tab(&mut self, index: usize) {
        if self.parts.panes.focus_tab(index) {
            std::mem::swap(&mut self.split.tab_rows, &mut self.split.other_rows);
            self.halve();
        }
        // Показанный файл закрывает настройки.
        self.close_setup();
        self.reset_for_shown_file();
    }

    /// Следующая (`step` 1) или предыдущая (-1) вкладка своей панели по кругу.
    pub(crate) fn cycle(&mut self, step: isize) {
        if let Some(index) = self.parts.panes.cycled(step) {
            self.switch_tab(index);
        }
    }

    /// Запись завершена: закрываются ждавшие её вкладки, файлы которых записаны; после отказа
    /// записи вкладки остаются.
    pub(crate) fn close_saved(&mut self, failed: bool) {
        let closing = self.parts.guard.take_closing();
        if failed {
            return;
        }
        let (clean, dirty): (Vec<PathBuf>, Vec<PathBuf>) = closing.into_iter().partition(|path| {
            self.parts
                .panes
                .index_of(path)
                .is_some_and(|index| !self.parts.texts[&self.parts.panes[index]].is_dirty())
        });
        self.parts.guard.close_after(dirty);
        if !clean.is_empty() {
            self.send(TextsMsg::Drop(clean));
        }
    }

    /// Показан другой файл: всё, что относилось к прежнему, сбрасывается.
    pub(crate) fn reset_for_shown_file(&mut self) {
        self.parts.texts.stop_scrolling();
        self.parts.mouse.reset_for_shown_file();
        // Поиск в прежнем файле закрывается вместе с его подсветкой.
        if self.parts.prompt.asking(&[PromptKind::Find]) {
            self.dismiss();
        }
        self.parts.guard.acted();
        self.parts.texts.shown_changed(self.parts.panes.shown());
        let over = self.parts.mouse.over_bar();
        self.parts.mouse.hover_bar(over);
        self.update_cursor_icon();
        self.painter.forget_rows();
        self.blame_shown();
        self.ask_preview();

        self.slide_tabs(0, true);
        self.parts.blink.restart();
        self.redraw();
    }

    /// Раскладывает вкладки по рядам под ширину окна и прокручивает ряды своей панели на `shift`;
    /// `show` - ещё и настолько, чтобы показанная вкладка была видна. Показанная вкладка другой
    /// панели видна всегда. Возвращает, сдвинулись ли ряды своей панели.
    pub(crate) fn slide_tabs(&mut self, shift: isize, show: bool) -> bool {
        let Some(window) = self.screen() else {
            return false;
        };
        let scale = scale(window, self.split);
        let len = self.parts.panes.len();
        let tabs = self.parts.texts.ordered(self.parts.panes.tabs());
        // Ширина полосы вкладок от числа их рядов не зависит.
        if let Some(other) = other_layout(window, self.split) {
            let panes = self.parts.panes.sides();
            let span = panes.span(!panes.right(self.parts.panes.active()), len);
            let shown = panes.other.saturating_sub(span.start);
            let (rows, row) = tab_row(
                &mut self.painter,
                scale,
                &tabs[span],
                other.tabs.width,
                shown,
            );
            let page = rows.min(paint::TAB_ROWS);
            let top = tab_top(self.parts.panes.sides().other_top, 0, rows, page, row);
            self.parts.panes.set_other_top(top);
            self.split.other_rows = page;
        }
        let width = layout(window, self.split).tabs.width;
        let own = self.parts.panes.sides().own(self.parts.panes.active(), len);
        let shown = self.parts.panes.active().saturating_sub(own.start);
        let (rows, row) = tab_row(&mut self.painter, scale, &tabs[own], width, shown);
        let page = rows.min(paint::TAB_ROWS);
        let top = tab_top(
            self.parts.panes.top(),
            shift,
            rows,
            page,
            row.filter(|_| show),
        );
        self.split.tab_rows = page;

        self.parts.panes.set_top(top)
    }

    /// Нажатие в полосе вкладок: вкладка показывается, нажатие на её знак закрытия закрывает её.
    pub(crate) fn tab(&mut self) {
        match self.parts.mouse.tab_hit() {
            Some((index, true)) => {
                self.focus(false);
                if let Some(path) = self.parts.panes.get(index).map(Path::to_owned) {
                    self.send(PanesMsg::Close(Closing::Tab(path)));
                }
            }
            Some((index, false)) => {
                let at = (self.parts.mouse.window().x, self.parts.mouse.window().y);
                // Призрак идёт от места вкладки при нажатии.
                let spot = (self.painter.hits())
                    .find(paint::Target::Tab(index, false))
                    .map_or((at.0 as f32, at.1 as f32), |hit| {
                        (hit.rect.left, hit.rect.top as f32)
                    });
                self.switch_tab(index);
                let index = self.parts.panes.active();
                self.parts
                    .panes
                    .set_tab_drag(Some(crate::editor::panes::TabDrag {
                        index,
                        from: at,
                        spot,
                        moving: false,
                        target: None,
                    }));
            }
            None => self.focus(false),
        }
    }

    /// Колесо или тачпад над вкладками прокручивают их по рядам: путь пальцев копится, пока
    /// не наберётся на ряд.
    pub(crate) fn scroll_tabs(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        let rows = match self.wheel(delta, phase) {
            // Колесо вбок даёт нулевой путь: вкладки от него не листаются.
            crate::editor::scroll::WheelInput::Push(lines) if lines != 0.0 => lines.signum(),
            crate::editor::scroll::WheelInput::Push(_) => 0.0,
            crate::editor::scroll::WheelInput::Drag(lines) => self.parts.panes.swipe(lines),
            crate::editor::scroll::WheelInput::Release => {
                self.parts.panes.swipe_end();
                0.0
            }
        };
        if rows != 0.0 && self.slide_tabs(rows as isize, false) {
            self.redraw();
        }
    }
}
