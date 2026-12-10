//! Вкладки: открытие файла и чтение его в фоне, переключение и закрытие, раскладка вкладок по
//! рядам и их прокрутка.

use crate::app::{FileEvent, ViewEvent};
use crate::chat::chats::Claude;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use pepe_core::{Buffer, Editor};
use winit::event::{MouseScrollDelta, TouchPhase};

use crate::text::{Phrase, Text, t};
use crate::{
    app::{App, Event},
    chrome::status::BackgroundWork,
    editor::{
        commands::reveal,
        layout::layout,
        layout::{other_layout, scale},
    },
    search::prompt::PromptKind,
    viewers::ViewKind,
};
use crate::{chrome::settings, files::save::stamp, paint, viewers::picture};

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
        self.find.loaded(&path);
        if let Some(index) = self.tabs.index_of(&path) {
            return self.activate(index);
        }
        self.begin(BackgroundWork::Opening);
        let video = ViewKind::of(&path) == ViewKind::Video;
        if video {
            self.begin(BackgroundWork::ReadingVideoFrame);
        }
        let proxy = self.proxy.clone();
        let encoding = self.tabs.resumed_encoding(&path);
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
        self.history.jump_target = None;
        self.tabs.panes.aside.take_if(|aside| aside == path);
        self.history.skip_history.remove(path);
        self.claude(Claude::TabClosed(path.to_owned()));
        self.fail(message);
    }

    /// Прочитанный файл встаёт новой вкладкой; файл, уже открытый за время чтения, не дублируется.
    /// Файл, с которого предпросмотр поиска ушёл за время чтения, отбрасывается.
    pub(crate) fn show(&mut self, buffer: Buffer) {
        let path = buffer.path();
        let peeked = self
            .find
            .grep()
            .peek
            .as_ref()
            .and_then(|peek| peek.temporary.as_deref());
        let peeked = peeked == Some(path);
        if self.find.loaded(path) && !peeked && self.tabs.index_of(path).is_none() {
            let path = path.to_owned();
            self.forget_path(&path);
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
            self.files.watch(&dir);
        }
        let aside = self.tabs.panes.aside.as_deref() == Some(buffer.path());
        let index = self.tabs.index_of(buffer.path()).unwrap_or_else(|| {
            let len = self.tabs.list.len();
            let (at, right) = match aside {
                true => self.tabs.panes.aside_slot(self.tabs.active, len),
                false => {
                    let own = self.tabs.panes.own(self.tabs.active, len);
                    let paths = self.tabs.list[own.clone()].iter();
                    let paths = paths.map(|editor| editor.buffer().path());
                    let at = own.start + slot(&self.tabs.order, paths, buffer.path());

                    (at, self.tabs.panes.right(self.tabs.active))
                }
            };
            if aside {
                self.tabs.panes.aside = None;
            }
            self.tabs.list.insert(at, Editor::new(buffer));
            self.recall_placement(at);
            self.tabs
                .panes
                .opened(&mut self.tabs.active, at, right, len);
            self.text_changed(at);
            self.ask_blame(at);
            self.ask_diff(at);
            let path = self.tabs.list[at].buffer().path().to_owned();
            self.remap_problems(&path);
            if ViewKind::of(&path) == ViewKind::Video {
                self.viewers.await_frame(path);
            }

            at
        });
        let path = self.tabs[index].buffer().path().to_owned();
        self.project(crate::project::welcome::Project::Rescue(
            crate::project::rescue::Rescue::Take(path),
        ));
        // Первый открытый файл языка: нет грамматики - окошко нехватки; сервер запускается.
        if let Some(language) = self.language(index) {
            self.need_grammar(language);
            self.prepare_server(language);
        }
        // Переход по истории и вкладки сеанса в историю не пишутся.
        match self
            .history
            .skip_history
            .remove(self.tabs.list[index].buffer().path())
        {
            true => self.show_tab(index),
            false => self.activate(index),
        }
        self.place_caret_at_target();
        // Файл открыт ради предпросмотра поиска: встаёт на найденное.
        self.place_peek();
        let path = self.tabs.list[index].buffer().path().to_owned();
        let command = self.chrome.settings().claude.clone();
        self.claude(Claude::ScriptShown(path, command));
        // Вкладки прошлого сеанса читаются в произвольном порядке: показанной остаётся та, что
        // была показана.
        if let Some(shown) = self
            .tabs
            .resumed
            .as_ref()
            .and_then(|shown| self.tabs.index_of(shown))
        {
            self.show_tab(shown);
        }
        self.tabs.regroup();
        if !self.busy.opening() {
            self.tabs.resumed = None;
            self.tabs.order.clear();
            (self.tabs.order_cut, self.tabs.order_other) = (None, None);
        }
    }

    pub(crate) fn activate(&mut self, index: usize) {
        if index != self.tabs.active {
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
        let right = self.tabs.panes.right(self.tabs.active);
        self.tabs.panes.focus(&mut self.tabs.active, index);
        if self.tabs.panes.cut.is_some() && self.tabs.panes.right(self.tabs.active) != right {
            std::mem::swap(&mut self.tabs.top, &mut self.tabs.panes.other_top);
            std::mem::swap(&mut self.split.tab_rows, &mut self.split.other_rows);
            self.halve();
        }
        // Показанный файл закрывает настройки.
        self.close_setup();
        self.reset_for_shown_file();
    }

    /// Следующая (`step` 1) или предыдущая (-1) вкладка своей панели по кругу.
    pub(crate) fn cycle(&mut self, step: isize) {
        let own = self.tabs.panes.own(self.tabs.active, self.tabs.list.len());
        let count = own.len() as isize;
        if count > 0 {
            let at = (self.tabs.active - own.start) as isize + step;
            self.switch_tab(own.start + at.rem_euclid(count) as usize);
        }
    }

    /// Закрывает вкладку; о файле с несохранёнными правками спрашивает окошко.
    pub(crate) fn close(&mut self, index: usize) {
        if index < self.tabs.list.len() {
            self.close_tabs(|other| other == index);
        }
    }

    /// Закрывает вкладки, номера которых подходят под `closes`. О вкладках с несохранёнными
    /// правками спрашивает окошко.
    pub(crate) fn close_tabs(&mut self, closes: impl Fn(usize) -> bool) {
        let doomed: Vec<usize> = (0..self.tabs.list.len())
            .filter(|&index| closes(index))
            .collect();
        let mut dirty = Vec::new();
        for &index in doomed.iter().rev() {
            match self.tabs.list[index].is_dirty() {
                true => dirty.push(self.tabs.list[index].buffer().path().to_owned()),
                false => self.remove_tab(index),
            }
        }
        self.reset_for_shown_file();
        if !dirty.is_empty() {
            dirty.reverse();
            self.ask_unsaved(false, dirty);
        }
    }

    /// Убрать вкладки файлов `paths` без вопроса о правках - единственная точка: файл убран в
    /// корзину, ответ "Закрыть вкладку", записанные перед закрытием, смена проекта.
    pub(crate) fn drop_tabs(&mut self, paths: &[PathBuf]) {
        for path in paths {
            if let Some(index) = self.tabs.index_of(path) {
                self.remove_tab(index);
            }
        }
        self.reset_for_shown_file();
    }

    /// Запись завершена: закрываются ждавшие её вкладки, файлы которых записаны; после отказа
    /// записи вкладки остаются.
    pub(crate) fn close_saved(&mut self, failed: bool) {
        let closing = std::mem::take(&mut self.tabs.closing);
        if failed {
            return;
        }
        let (clean, dirty): (Vec<PathBuf>, Vec<PathBuf>) = closing.into_iter().partition(|path| {
            self.tabs
                .index_of(path)
                .is_some_and(|index| !self.tabs.list[index].is_dirty())
        });
        self.tabs.closing = dirty;
        if !clean.is_empty() {
            self.drop_tabs(&clean);
        }
    }

    /// Убирает вкладку `index` и всё, что помнилось о её файле, без вопроса о правках:
    /// вызывающий проверил. Номер показанной вкладки пересчитывается.
    pub(crate) fn remove_tab(&mut self, index: usize) {
        let closed = self.tabs.list.remove(index);
        let placement = crate::project::places::Placement::of(&closed);
        let path = closed.buffer().path().to_owned();
        self.project(crate::project::welcome::Project::Remember(path, placement));
        (self.tabs.panes).closed(&mut self.tabs.active, index, self.tabs.list.len());
        let path = closed.buffer().path();
        self.claude(Claude::TabClosed(path.to_owned()));
        self.forget_path(path);
        if let Some(dir) = path.parent() {
            self.unwatch(&[dir.to_owned()]);
        }
    }

    /// Забывает всё, что помнилось о тексте файла `path`, которого больше нет во вкладке под
    /// этим путём (закрыта или переехала). Замечания своих проверок остаются: они о файле на
    /// диске и показываются в дереве.
    pub(crate) fn forget_path(&mut self, path: &Path) {
        self.forget_file(path);
        self.lang.forget_file(path);
        self.viewers.forget(path);
        self.file_ops.forget(path);
    }

    /// Показан другой файл: всё, что относилось к прежнему, сбрасывается.
    pub(crate) fn reset_for_shown_file(&mut self) {
        self.tabs.scroller.stop();
        self.tabs.horizontal_scroller.stop();
        self.tabs.scroll_target = None;
        self.mouse.reset_for_shown_file();
        // Поиск в прежнем файле закрывается вместе с его подсветкой.
        if self.find.asking(&[PromptKind::Find]) {
            self.dismiss();
        }
        self.guard.acted();
        self.tabs.shown = self.tabs.shown().map_or(0.0, Editor::top);
        self.tabs.scrolled = None;
        let over = self.mouse.over_bar();
        self.mouse.hover_bar(over);
        self.update_cursor_icon();
        self.painter.forget_rows();
        self.blame_shown();
        self.ask_preview();

        self.slide_tabs(0, true);
        self.blink.restart();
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
        let len = self.tabs.list.len();
        // Ширина полосы вкладок от числа их рядов не зависит.
        if let Some(other) = other_layout(window, self.split) {
            let span = self
                .tabs
                .panes
                .span(!self.tabs.panes.right(self.tabs.active), len);
            let shown = self.tabs.panes.other.saturating_sub(span.start);
            let (rows, row) = tab_row(
                &mut self.painter,
                scale,
                &self.tabs.list[span],
                other.tabs.width,
                shown,
            );
            let page = rows.min(paint::TAB_ROWS);
            self.tabs.panes.other_top = tab_top(self.tabs.panes.other_top, 0, rows, page, row);
            self.split.other_rows = page;
        }
        let width = layout(window, self.split).tabs.width;
        let own = self.tabs.panes.own(self.tabs.active, len);
        let shown = self.tabs.active.saturating_sub(own.start);
        let (rows, row) = tab_row(&mut self.painter, scale, &self.tabs.list[own], width, shown);
        let page = rows.min(paint::TAB_ROWS);
        let top = tab_top(self.tabs.top, shift, rows, page, row.filter(|_| show));
        self.split.tab_rows = page;

        std::mem::replace(&mut self.tabs.top, top) != top
    }

    /// Нажатие в полосе вкладок: вкладка показывается, нажатие на её знак закрытия закрывает её.
    pub(crate) fn tab(&mut self) {
        match self.mouse.tab_hit() {
            Some((index, true)) => {
                self.focus(false);
                self.close(index);
            }
            Some((index, false)) => {
                let at = (self.mouse.window().x, self.mouse.window().y);
                // Призрак идёт от места вкладки при нажатии.
                let spot = (self.painter.hits())
                    .find(paint::Target::Tab(index, false))
                    .map_or((at.0 as f32, at.1 as f32), |hit| {
                        (hit.rect.left, hit.rect.top as f32)
                    });
                self.switch_tab(index);
                self.tabs.drag = Some(crate::editor::panes::TabDrag {
                    index: self.tabs.active,
                    from: at,
                    spot,
                    moving: false,
                    target: None,
                });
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
            crate::editor::scroll::WheelInput::Drag(lines) => {
                self.tabs.pending_swipe += lines;
                let rows = self.tabs.pending_swipe.trunc();
                self.tabs.pending_swipe -= rows;
                rows
            }
            crate::editor::scroll::WheelInput::Release => {
                self.tabs.pending_swipe = 0.0;
                0.0
            }
        };
        if rows != 0.0 && self.slide_tabs(rows as isize, false) {
            self.redraw();
        }
    }
}

/// Вид файла `path` вместо текста: картинка приходит раньше вкладки (вкладка встаёт уже с ней),
/// у архива - список содержимого, у PDF - документ.
fn read_view(path: &Path, proxy: &crate::app::Proxy) {
    match ViewKind::of(path) {
        ViewKind::Picture => {
            let _ = proxy.send_event(Event::View(ViewEvent::PictureDecoded(
                path.to_owned(),
                picture::open(path),
            )));
        }
        ViewKind::Archive(format) => {
            let _ = proxy.send_event(Event::View(ViewEvent::ArchiveOpened(
                path.to_owned(),
                format,
            )));
            let (path, proxy) = (path.to_owned(), proxy.clone());
            proxy.spawn(move || {
                let listing = crate::viewers::archive::list(&path, format);
                let target = crate::viewers::archive::target_name(&path);
                Event::View(ViewEvent::ArchiveListed(path, listing, target))
            });
        }
        ViewKind::Pdf => {
            let pages =
                proxy.map(|(path, job, page)| Event::View(ViewEvent::PdfPage(path, job, page)));
            let opened = crate::viewers::pdf::open(path, pages);
            let _ = proxy.send_event(Event::View(ViewEvent::PdfOpened(path.to_owned(), opened)));
        }
        ViewKind::Video | ViewKind::Text => {}
    }
}

/// Ответ `Loaded` о файле, который читает поток открытия: уходит ровно один раз, а поток,
/// упавший до ответа, отвечает ошибкой при раскрутке. Без ответа работа `Opening` висела бы,
/// и клавиши правки ждали бы файла вечно.
struct Answer(Option<(PathBuf, crate::app::Proxy)>);

impl Answer {
    fn send(&mut self, loaded: Result<Buffer, (PathBuf, String)>) {
        if let Some((_, proxy)) = self.0.take() {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::File(FileEvent::Loaded(loaded)));
        }
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        if let Some((path, _)) = &self.0 {
            let failure = Phrase::ReadFailed(&path.display()).to_string();
            self.send(Err((path.clone(), failure)));
        }
    }
}

/// Кадр-превью и сведения о видео `path`; `read` - файл прочитался. Событие `Video` приходит
/// на каждое чтение видео: оно закрывает работу `ReadingVideoFrame`.
fn read_frame(path: PathBuf, read: bool, proxy: &crate::app::Proxy) {
    let (frame, info) = match read.then(|| crate::viewers::video::open(&path)) {
        Some(Ok((frame, info))) => (Ok(frame), info),
        Some(Err(error)) => (Err(error), String::new()),
        None => (Err(String::new()), String::new()),
    };
    let _ = proxy.send_event(Event::View(ViewEvent::Video(path, frame, info)));
}

/// Место новой вкладки `path`: вкладка сеанса `order` встаёт перед первой открытой вкладкой
/// сеанса, стоящей в нём дальше неё; остальные - в конец.
fn slot<'a>(order: &[PathBuf], tabs: impl Iterator<Item = &'a Path>, path: &Path) -> usize {
    let rank = |path: &Path| order.iter().position(|known| known == path);
    let own = rank(path);
    let mut count = 0;
    for tab in tabs {
        if own.is_some_and(|own| rank(tab).is_some_and(|other| other > own)) {
            return count;
        }
        count += 1;
    }

    count
}

/// Число рядов вкладок `tabs` в полосе шириной `width` и ряд вкладки `shown` из них.
fn tab_row(
    painter: &mut paint::Painter,
    scale: f32,
    tabs: &[Editor],
    width: usize,
    shown: usize,
) -> (usize, Option<usize>) {
    let placed = painter.tab_places(scale, tabs, width);
    let rows = (placed.iter()).map(|&(row, ..)| row + 1).max().unwrap_or(1);

    (rows, placed.get(shown).map(|&(row, ..)| row))
}

/// Верхний видимый ряд вкладок после прокрутки на `shift` рядов, если рядов `rows`, а на экране
/// их `page`: не дальше последнего ряда и так, чтобы ряд `show` был виден.
fn tab_top(top: usize, shift: isize, rows: usize, page: usize, show: Option<usize>) -> usize {
    let mut top = top.saturating_add_signed(shift) as f64;
    if let Some(row) = show.map(|row| row as f64) {
        top += reveal(row, row + 1.0, top, page as f64);
    }

    (top as usize).min(rows - page)
}

/// Создаёт файл с текстом `text`, если его нет; существующий не трогает.
fn create(path: &Path, text: &str) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => file.write_all(text.as_bytes()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_ends_even_when_the_reading_thread_falls() {
        let (mut app, events) = crate::app::tests::headless();
        app.begin(BackgroundWork::Opening);
        let path = PathBuf::from("/p/broken.png");
        let proxy = app.proxy.clone();
        let fallen = crate::infra::guard::spawn("тест", move || {
            let _answer = Answer(Some((path, proxy)));
            panic!("разборщик упал");
        });
        assert!(fallen.join().is_err());
        let event = events.recv().unwrap();
        assert!(
            matches!(&event, Event::File(FileEvent::Loaded(Err((path, _)))) if path.ends_with("broken.png"))
        );
        assert_eq!(crate::app::finished(&event), Some(BackgroundWork::Opening));
        assert!(app.busy.finish(BackgroundWork::Opening));
        assert!(!app.busy.opening());
        // Ответ уже ушёл: второго при раскрутке нет.
        let mut answer = Answer(Some((PathBuf::from("/p/a.txt"), app.proxy.clone())));
        answer.send(Err((PathBuf::from("/p/a.txt"), String::new())));
        drop(answer);
        assert!(events.recv().is_ok());
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn session_tabs_take_their_places_whatever_order_they_are_read_in() {
        let order: Vec<PathBuf> = ["/a", "/b", "/c"].map(PathBuf::from).into();
        let at =
            |tabs: &[&str], path: &str| slot(&order, tabs.iter().map(Path::new), Path::new(path));
        assert_eq!(at(&[], "/c"), 0);
        assert_eq!(at(&["/c"], "/a"), 0);
        assert_eq!(at(&["/a", "/c"], "/b"), 1);
        // Файл не из сеанса встаёт в конец, вкладки не из сеанса не мешают.
        assert_eq!(at(&["/a", "/c"], "/x"), 2);
        assert_eq!(at(&["/x", "/c"], "/b"), 1);
    }

    #[test]
    fn tab_rows_scroll_within_their_count_and_keep_the_shown_row_visible() {
        // Пять рядов, на экране три.
        assert_eq!(tab_top(0, 1, 5, 3, None), 1);
        assert_eq!(tab_top(1, 9, 5, 3, None), 2);
        assert_eq!(tab_top(1, -9, 5, 3, None), 0);
        assert_eq!(tab_top(0, 0, 5, 3, Some(4)), 2);
        assert_eq!(tab_top(2, 0, 5, 3, Some(0)), 0);
        assert_eq!(tab_top(1, 0, 5, 3, Some(2)), 1);
        // Рядов стало меньше, чем было прокручено.
        assert_eq!(tab_top(2, 0, 1, 1, None), 0);
    }
}
