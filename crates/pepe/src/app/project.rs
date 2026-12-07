//! Вкладки и панель файлов: открытие, переключение и закрытие файлов, чтение каталогов в
//! фоне, прокрутка дерева и вкладок.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    thread,
    time::Instant,
};

use pepe_core::{Buffer, Editor, Entry};
use winit::{
    event::{MouseScrollDelta, TouchPhase},
    keyboard::{Key, NamedKey},
};

use super::{
    App, Ask, Event, Work, layout, other_layout, reveal, scale,
    view::{View, ViewKind},
};
use crate::{paint, picture, save::stamp, settings};

const TAB_UNSAVED: &str =
    "в файле несохранённые правки: Ctrl+S - сохранить, закрыть ещё раз - закрыть без сохранения";

impl App {
    /// Читает каталог в фоновом потоке; содержимое приходит событием `Listed`.
    /// `quiet` - сверка с диском, о которой пользователь не просил: без подписи в строке
    /// статуса; каталог, который не читается, считается пустым.
    pub(super) fn list(&mut self, dir: PathBuf, quiet: bool) {
        if !quiet {
            self.begin(Work::Listing);
        }
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            let listed = match read(&dir) {
                Err(_) if quiet => Ok(Vec::new()),
                listed => listed.map_err(|error| format!("{}: {error}", dir.display())),
            };
            Event::Listed(dir, listed, !quiet)
        });
    }

    /// Перечитывает каталоги `dirs` одним фоновым потоком, молча: каждый приходит событием
    /// `Listed`.
    pub(super) fn list_all(&mut self, dirs: Vec<PathBuf>) {
        if dirs.is_empty() {
            return;
        }
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            for dir in dirs {
                let listed = read(&dir).unwrap_or_default();
                // Ошибка отправки означает, что цикл событий уже завершён.
                if proxy
                    .send_event(Event::Listed(dir, Ok(listed), false))
                    .is_err()
                {
                    return;
                }
            }
        });
    }

    /// Показывает файл во вкладке: открытый - сразу, иначе читает его в фоновом потоке,
    /// текст приходит событием `Loaded`.
    pub(super) fn open_file(&mut self, path: PathBuf) {
        self.load(path, None);
    }

    /// Ctrl+запятая: файл настроек открывается вкладкой; если его нет, он создаётся с образцом.
    pub(super) fn open_settings(&mut self) {
        match settings::path() {
            Some(path) => self.load(path, Some(settings::TEMPLATE.into())),
            None => self.fail("не найден каталог настроек: не задан HOME".into()),
        }
    }

    /// Показывает файл во вкладке, читая его в фоновом потоке; несуществующий файл сначала
    /// создаётся с текстом `template`.
    pub(super) fn load(&mut self, path: PathBuf, template: Option<String>) {
        self.find.grep.loading.remove(&path);
        if let Some(index) = self.tab_of(&path) {
            return self.activate(index);
        }
        self.begin(Work::Opening);
        let video = ViewKind::of(&path) == ViewKind::Video;
        if video {
            self.begin(Work::Framing);
        }
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            let mut answer = Answer(Some((path.clone(), proxy.clone())));
            let created = template.map_or(Ok(()), |template| create(&path, &template));
            let known = stamp(&path);
            // Канал или устройство читались бы без конца, и клавиши ждали бы файла вечно.
            let regular = created.and_then(|()| match fs::metadata(&path)?.is_file() {
                true => Ok(()),
                false => Err(io::Error::other("не обычный файл")),
            });
            let loaded = regular
                .and_then(|()| ViewKind::read(&path))
                .map_err(|error| (path.clone(), format!("{}: {error}", path.display())));
            // Отметка диска снята до чтения: изменение за время чтения будет замечено позже.
            let _ = proxy.send_event(Event::Stamped(path.clone(), known));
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
    pub(super) fn reread_view(&mut self, path: PathBuf) {
        let video = ViewKind::of(&path) == ViewKind::Video;
        if video {
            self.begin(Work::Framing);
        }
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            let _ = proxy.send_event(Event::Stamped(path.clone(), stamp(&path)));
            read_view(&path, &proxy);
            if video {
                read_frame(path, true, &proxy);
            }
        });
    }

    /// Файл `path` не открылся: место, ради которого его открывали, забыто, а чат, стенограмма
    /// которого это была, без вкладки не работает.
    pub(super) fn not_loaded(&mut self, path: &Path, message: String) {
        self.history.landing = None;
        self.panes.aside.take_if(|aside| aside == path);
        self.history.untraced.remove(path);
        self.talk.waiting.remove(path);
        if self.talk.chats.contains_key(path) {
            self.hang_up(path);
        }
        self.fail(message);
    }

    /// Прочитанный файл встаёт новой вкладкой; файл, уже открытый за время чтения, не дублируется.
    /// Файл, с которого предпросмотр поиска ушёл за время чтения, отбрасывается.
    pub(super) fn show(&mut self, buffer: Buffer) {
        let path = buffer.path();
        let peeked = (self.find.grep.peek.as_ref()).and_then(|peek| peek.temporary.as_deref());
        if self.find.grep.loading.remove(path)
            && peeked != Some(path)
            && self.tab_of(path).is_none()
        {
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
            self.watch(&dir);
        }
        let aside = self.panes.aside.as_deref() == Some(buffer.path());
        let index = self.tab_of(buffer.path()).unwrap_or_else(|| {
            let len = self.tabs.len();
            let (at, right) = match aside {
                true => self.panes.aside_slot(self.active, len),
                false => {
                    let own = self.panes.own(self.active, len);
                    let paths = self.tabs[own.clone()].iter();
                    let paths = paths.map(|editor| editor.buffer().path());
                    let at = own.start + slot(&self.session.order, paths, buffer.path());

                    (at, self.panes.right(self.active))
                }
            };
            if aside {
                self.panes.aside = None;
            }
            self.tabs.insert(at, Editor::new(buffer));
            self.panes.opened(&mut self.active, at, right, len);
            self.text_changed(at);
            self.blame(at);
            self.diff(at);
            let path = self.tabs[at].buffer().path().to_owned();
            self.remerge(&path);
            if ViewKind::of(&path) == ViewKind::Video {
                self.views.insert(path, View::Frame(None));
            }

            at
        });
        // Первый открытый файл языка запускает его языковой сервер.
        if let Some(language) = self.language(index) {
            self.warm(language);
        }
        // Переход по истории и вкладки сеанса в историю не пишутся.
        match self
            .history
            .untraced
            .remove(self.tabs[index].buffer().path())
        {
            true => self.show_tab(index),
            false => self.activate(index),
        }
        self.land();
        // Файл открыт ради предпросмотра поиска: встаёт на найденное.
        self.place_peek();
        let path = self.tabs[index].buffer().path().to_owned();
        self.script_shown(&path);
        // Вкладки прошлого сеанса читаются в произвольном порядке: показанной остаётся та, что
        // была показана.
        if let Some(shown) = self
            .session
            .resumed
            .as_ref()
            .and_then(|shown| self.tab_of(shown))
        {
            self.show_tab(shown);
        }
        self.regroup();
        if !self.opening() {
            self.session.resumed = None;
            self.session.order.clear();
            (self.session.cut, self.session.other) = (None, None);
        }
    }

    pub(super) fn tab_of(&self, path: &Path) -> Option<usize> {
        self.tabs
            .iter()
            .position(|editor| editor.buffer().path() == path)
    }

    pub(super) fn activate(&mut self, index: usize) {
        if index != self.active {
            self.trace();
        }
        self.show_tab(index);
    }

    /// Показывает вкладку `index`, не записывая уход с прежней в историю переходов.
    pub(super) fn show_tab(&mut self, index: usize) {
        self.panes.focus(&mut self.active, index);
        // Показанный файл сменяет экран настроек.
        self.setup.shown = None;
        self.settle();
    }

    /// Открывает в этом окне другой проект. Несохранённые правки сначала сохраняют: вкладки
    /// прежнего проекта закрываются.
    pub(super) fn switch_project(&mut self, root: PathBuf) {
        if self.is_dirty() {
            return self.say(
                "есть несохранённые файлы: сохраните их (Ctrl+S) перед сменой проекта".into(),
            );
        }
        self.keep(super::welcome::Keep::Now);
        while !self.tabs.is_empty() {
            self.remove_tab(0);
        }
        (self.active, self.panes.cut) = (0, None);
        (self.find.listing, self.setup.shown) = (false, None);
        self.history.clear();
        self.painter.forget_rows();
        self.open_project(root);
    }

    /// Следующая (`step` 1) или предыдущая (-1) вкладка своей панели по кругу.
    pub(super) fn cycle(&mut self, step: isize) {
        let own = self.panes.own(self.active, self.tabs.len());
        let count = own.len() as isize;
        if count > 0 {
            let at = (self.active - own.start) as isize + step;
            self.activate(own.start + at.rem_euclid(count) as usize);
        }
    }

    /// Закрывает вкладку; первое закрытие файла с несохранёнными правками только предупреждает.
    pub(super) fn close(&mut self, index: usize) {
        let Some(editor) = self.tabs.get(index) else {
            return;
        };
        let path = editor.buffer().path();
        let warned = index == self.active && self.file_ops.closing.as_deref() == Some(path);
        if editor.is_dirty() && !warned {
            self.file_ops.closing = Some(path.to_owned());
            self.activate(index);

            return self.say(TAB_UNSAVED.into());
        }
        self.remove_tab(index);
        self.settle();
    }

    /// Закрывает вкладки, номера которых подходят под `closes`. Вкладки с несохранёнными
    /// правками остаются, о них - строка статуса.
    pub(super) fn close_tabs(&mut self, closes: impl Fn(usize) -> bool) {
        let doomed: Vec<usize> = (0..self.tabs.len())
            .filter(|&index| closes(index))
            .collect();
        let mut kept = 0;
        for &index in doomed.iter().rev() {
            match self.tabs[index].is_dirty() {
                true => kept += 1,
                false => self.remove_tab(index),
            }
        }
        self.settle();
        if kept > 0 {
            self.say(format!(
                "не закрыто вкладок с несохранёнными правками: {kept}; Ctrl+S - сохранить"
            ));
        }
    }

    /// Убирает вкладку `index` и всё, что помнилось о её файле, без вопроса о правках:
    /// вызывающий проверил. Номер показанной вкладки пересчитывается.
    pub(super) fn remove_tab(&mut self, index: usize) {
        let closed = self.tabs.remove(index);
        (self.panes).closed(&mut self.active, index, self.tabs.len());
        let path = closed.buffer().path();
        self.hang_up(path);
        self.forget_path(path);
        if let Some(dir) = path.parent() {
            self.unwatch(&[dir.to_owned()]);
        }
    }

    /// Забывает всё, что помнилось о тексте файла `path`, которого больше нет во вкладке под
    /// этим путём (закрыта или переехала). Замечания своих проверок остаются: они о файле на
    /// диске и показываются в дереве.
    pub(super) fn forget_path(&mut self, path: &Path) {
        self.file_ops.disk.remove(path);
        self.shut(path);
        self.known.remove(path);
        self.defs.parents.retain(|(file, _), _| file != path);
        self.views.remove(path);
        self.file_ops.stamps.remove(path);
        self.hint.infos.retain(|(file, ..), _| file != path);
        self.problems.underlined.remove(path);
    }

    /// Показан другой файл: всё, что относилось к прежнему, сбрасывается.
    pub(super) fn settle(&mut self) {
        self.scroller.stop();
        self.sideways.stop();
        (self.mouse.dragging, self.mouse.grabbed) = (false, None);
        self.mouse.clicks.reset();
        self.file_ops.doomed = None;
        // Поиск в прежнем файле закрывается вместе с его подсветкой.
        if self.find.asking(&[Ask::Find]) {
            self.dismiss();
        }
        // Гаснет только предупреждение о закрытии прежней вкладки: остальные сообщения ждут
        // действия пользователя.
        if self.notice.as_deref() == Some(TAB_UNSAVED) {
            self.notice = None;
        }
        let shown = self
            .tabs
            .get(self.active)
            .map(|editor| editor.buffer().path());
        (self.file_ops.closing).take_if(|path| Some(path.as_path()) != shown);
        self.guard.acted();
        self.shown = self.tabs.get(self.active).map_or(0.0, Editor::top);
        self.scrolled = None;
        self.mouse.hovered = self.over_bar();
        self.aim();
        self.painter.forget_rows();
        self.blame_shown();
        self.ask_preview();

        self.slide_tabs(0, true);
        self.blinked = Instant::now();
        self.redraw();
    }

    /// Нажатие в панели файлов: панель принимает клавиши, строка под указателем выбирается;
    /// каталог раскрывается или сворачивается, файл открывается.
    pub(super) fn pick(&mut self) {
        let Some(surface) = &self.surface else {
            return;
        };
        let window = surface.window();
        let scale = scale(window, self.split);
        self.file_ops.doomed = None;
        // Нижняя строка панели - кнопка настроек.
        let panel = layout(window, self.split).panel;
        // Высота от верха панели: над ней заголовок окна.
        let at = self.mouse.window.y - panel.top as f64;
        let panel = panel.height;
        if at >= panel.saturating_sub(paint::footer_height(scale)) as f64 {
            if self.mouse.hot == paint::Hover::Footer {
                self.open_setup(0);
            }
            return;
        }
        // Шапка переключает дерево и список, кнопка в ней создаёт файл.
        let above = self.head_height(scale) as f64;
        if at < above {
            return match self.mouse.hot {
                paint::Hover::Head(paint::HeadSpot::Add) => self.ask_create(),
                paint::Hover::Head(paint::HeadSpot::Segment(0)) => {
                    self.find.listing = false;
                    self.redraw();
                }
                paint::Hover::Head(_) if self.review.base.is_some() => self.review(true),
                _ => {}
            };
        }
        let (y, row) = (at - above, paint::row_height(scale) as f64);
        if self.find.listing {
            let row = (self.find.hits_scroll).row_at(y, row);

            return self.pick_hit(row);
        }
        let row = paint::tree_row(y, scale, &self.tree);
        self.focus(true);
        if row < self.tree.nodes().len() {
            self.tree.select(row);
            self.enter(row);
        }
        self.redraw();
    }

    /// Раскрывает или сворачивает каталог в строке `row`; файл открывает и отдаёт клавиши ему.
    fn enter(&mut self, row: usize) {
        match self.tree.nodes().get(row) {
            Some(node) if node.dir => {
                // Сворачиваемый каталог и раскрытые под ним уходят из дерева вместе с подписками.
                let nodes = &self.tree.nodes()[row..];
                let folded: Vec<PathBuf> = match node.open {
                    true => (nodes.iter())
                        .take_while(|under| under.depth > node.depth || under.path == node.path)
                        .filter(|under| under.open)
                        .map(|under| under.path.clone())
                        .collect(),
                    false => Vec::new(),
                };
                if let Some(dir) = self.tree.toggle(row).map(Path::to_owned) {
                    self.list(dir, false);
                }
                self.unwatch(&folded);
                // Свёрнутый каталог мог оставить область просмотра ниже последней строки.
                self.tree_glide.stop();
                self.tree.scroll(0.0, self.tree_page());
            }
            Some(node) => {
                self.open_file(node.path.clone());
                self.focus(false);
            }
            None => {}
        }
    }

    /// Shift+Enter в дереве: выбранный файл открывается в соседней панели редактора.
    pub(super) fn open_aside_picked(&mut self) {
        let node = (self.tree.selected()).and_then(|row| self.tree.nodes().get(row));
        if let Some(path) = node.filter(|node| !node.dir).map(|node| node.path.clone()) {
            self.go_aside(path, None, false);
        }
    }

    /// Клавиша, нажатая, пока клавиши принимает панель файлов: стрелки ходят по дереву,
    /// Enter раскрывает каталог или открывает файл, Escape возвращает клавиши редактору.
    pub(super) fn browse(&mut self, key: &Key, repeat: bool) {
        let Key::Named(key) = key else {
            return;
        };
        if self.find.listing {
            return match key {
                NamedKey::ArrowDown => self.step(1),
                NamedKey::ArrowUp => self.step(-1),
                NamedKey::Enter => self.open_hit(self.mouse.modifiers.shift_key()),
                // Список найденного уступает место дереву файлов.
                NamedKey::Escape => {
                    self.find.listing = false;
                    self.focus(false);
                    self.redraw();
                }
                _ => {}
            };
        }
        match key {
            NamedKey::Insert => return self.ask_create(),
            NamedKey::F2 => return self.ask_rename(),
            // Удержание Delete не считается вторым нажатием.
            NamedKey::Delete if repeat => return,
            NamedKey::Delete => return self.trash(),
            _ => {}
        }
        let row = self.tree.selected();
        let node = row.and_then(|row| self.tree.nodes().get(row));
        let folder = node.map(|node| (node.dir, node.open));
        match (key, row) {
            (NamedKey::ArrowDown, _) => self.tree.step(1),
            (NamedKey::ArrowUp, _) => self.tree.step(-1),
            (NamedKey::Escape, _) => self.focus(false),
            (NamedKey::Enter, Some(_)) if self.mouse.modifiers.shift_key() => {
                return self.open_aside_picked();
            }
            (NamedKey::Enter, Some(row)) => self.enter(row),
            // Вправо: свёрнутый каталог раскрывается, с раскрытого выбор идёт внутрь.
            (NamedKey::ArrowRight, Some(row)) if folder == Some((true, false)) => self.enter(row),
            (NamedKey::ArrowRight, Some(row)) if self.tree.parent(row + 1) == Some(row) => {
                self.tree.step(1);
            }
            // Влево: раскрытый каталог сворачивается, с остальных строк выбор идёт на их каталог.
            (NamedKey::ArrowLeft, Some(row)) if folder == Some((true, true)) => self.enter(row),
            (NamedKey::ArrowLeft, Some(row)) => {
                if let Some(parent) = self.tree.parent(row) {
                    self.tree.select(parent);
                }
            }
            _ => return,
        }
        // Клавиши показывают выбранную строку: оставшийся доезд колеса её не уносит.
        self.tree_glide.stop();
        self.tree.reveal(self.tree_page());
        self.blinked = Instant::now();
        self.redraw();
    }

    /// Alt+1: спрятанная панель файлов показывается и принимает клавиши, показанная - принимает
    /// клавиши, а уже принимающая их - прячется.
    pub(super) fn toggle_panel(&mut self) {
        // Без проекта панели нет: показывать в ней нечего.
        if !self.has_project() {
            return;
        }
        if self.split.panel == 0.0 {
            self.split.panel = self.kept;
        } else if self.browsing {
            self.kept = std::mem::take(&mut self.split.panel);
        }
        self.focus(self.split.panel != 0.0);
        self.redraw();
    }

    /// Число строк дерева, помещающихся в панель файлов.
    pub(super) fn tree_page(&self) -> f64 {
        self.surface.as_ref().map_or(0.0, |surface| {
            let window = surface.window();
            let height = layout(window, self.split).panel.height;
            let scale = scale(window, self.split);
            // Сверху панели - шапка просмотра, внизу - подвал с кнопкой настроек.
            let taken = self.head_height(scale) + paint::footer_height(scale);

            paint::tree_page(height.saturating_sub(taken), scale)
        })
    }

    /// Клавиши переходят к панели файлов (`browsing`) или к редактору.
    pub(super) fn focus(&mut self, browsing: bool) {
        if std::mem::replace(&mut self.browsing, browsing) != browsing {
            self.blinked = Instant::now();
            self.redraw();
        }
    }

    /// Раскладывает вкладки по рядам под ширину окна и прокручивает ряды своей панели на `shift`;
    /// `show` - ещё и настолько, чтобы показанная вкладка была видна. Показанная вкладка другой
    /// панели видна всегда. Возвращает, сдвинулись ли ряды своей панели.
    pub(super) fn slide_tabs(&mut self, shift: isize, show: bool) -> bool {
        let Some(surface) = &self.surface else {
            return false;
        };
        let window = surface.window();
        let scale = scale(window, self.split);
        let len = self.tabs.len();
        // Ширина полосы вкладок от числа их рядов не зависит.
        if let Some(other) = other_layout(window, self.split) {
            let span = self.panes.span(!self.panes.right(self.active), len);
            let rows = (self.painter).tab_rows(scale, &self.tabs[span], other.tabs.width);
            let page = rows.min(paint::TAB_ROWS);
            self.panes.other_top = tab_top(self.panes.other_top, 0, rows, page, Some(rows - 1));
            self.split.other_rows = page;
        }
        let width = layout(window, self.split).tabs.width;
        let own = self.panes.own(self.active, len);
        let rows = self.painter.tab_rows(scale, &self.tabs[own], width);
        let page = rows.min(paint::TAB_ROWS);
        // Ряд показанной вкладки - нижний.
        let show = show.then_some(rows - 1);
        let top = tab_top(self.tab_top, shift, rows, page, show);
        self.split.tab_rows = page;

        std::mem::replace(&mut self.tab_top, top) != top
    }

    /// Вкладка под указателем в полосе вкладок своей или другой панели: номер в общем ряду и
    /// стоит ли указатель на её знаке закрытия.
    pub(super) fn tab_hit(&mut self) -> Option<(usize, bool)> {
        let window = self.surface.as_ref()?.window();
        let scale = scale(window, self.split);
        let (len, right) = (self.tabs.len(), self.panes.right(self.active));
        let own = (layout(window, self.split).tabs, self.panes.span(right, len));
        let own = (own.0, own.1, self.active, self.tab_top);
        let other = other_layout(window, self.split).map(|other| {
            let span = self.panes.span(!right, len);
            (other.tabs, span, self.panes.other, self.panes.other_top)
        });
        let (x, y) = (self.mouse.window.x, self.mouse.window.y);
        let (area, span, shown, top) = std::iter::once(own).chain(other).find(|(area, ..)| {
            let (left, top) = (area.left as f64, area.top as f64);
            (left..left + area.width as f64).contains(&x)
                && (top..top + area.height as f64).contains(&y)
        })?;
        let point = (x - area.left as f64, y - area.top as f64);
        let shown = shown.saturating_sub(span.start);
        let tabs = &self.tabs[span.clone()];
        let hit = (self.painter).tab_at(point, scale, tabs, (area.width, top), shown);

        hit.map(|(index, close)| (span.start + index, close))
    }

    /// Вкладка под указателем.
    pub(super) fn tab_under(&mut self) -> Option<usize> {
        self.tab_hit().map(|(index, _)| index)
    }

    /// Нажатие в полосе вкладок: вкладка показывается, нажатие на её знак закрытия закрывает её.
    pub(super) fn tab(&mut self) {
        let hit = self.tab_hit();
        self.focus(false);
        match hit {
            Some((index, true)) => self.close(index),
            Some((index, false)) => {
                self.activate(index);
                let at = (self.mouse.window.x, self.mouse.window.y);
                self.mouse.tab_drag = Some(super::panes::TabDrag {
                    index: self.active,
                    from: at,
                    moving: false,
                    target: None,
                });
            }
            None => {}
        }
    }

    /// Колесо или тачпад над панелью файлов прокручивают дерево.
    pub(super) fn roll(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        let Some((_, scale)) = self.pane_frame() else {
            return;
        };
        // Путь пальцев переводится в строки дерева, а не кода.
        let wheel = super::wheel_of(delta, phase, paint::row_height(scale) as f64);
        let page = self.tree_page();
        let moved = match self.find.listing {
            true => (self.find.hits_scroll).wheel(
                wheel,
                Instant::now(),
                self.find.hits.len(),
                page.floor().max(1.0) as usize,
            ),
            false => {
                let tree = &mut self.tree;
                (self.tree_glide).feed(wheel, Instant::now(), |lines| tree.scroll(lines, page))
            }
        };
        if moved {
            self.redraw();
        }
    }

    /// Колесо или тачпад над вкладками прокручивают их по рядам: путь пальцев копится, пока
    /// не наберётся на ряд.
    pub(super) fn roll_tabs(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        let rows = match self.wheel(delta, phase) {
            // Колесо вбок даёт нулевой путь: вкладки от него не листаются.
            crate::scroll::Wheel::Push(lines) if lines != 0.0 => lines.signum(),
            crate::scroll::Wheel::Push(_) => 0.0,
            crate::scroll::Wheel::Drag(lines) => {
                self.tabs_drag += lines;
                let rows = self.tabs_drag.trunc();
                self.tabs_drag -= rows;
                rows
            }
            crate::scroll::Wheel::Release => {
                self.tabs_drag = 0.0;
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
fn read_view(path: &Path, proxy: &super::Proxy) {
    match ViewKind::of(path) {
        ViewKind::Picture => {
            let _ = proxy.send_event(Event::Pictured(path.to_owned(), picture::open(path)));
        }
        ViewKind::Archive(format) => {
            let _ = proxy.send_event(Event::ArchiveOpened(path.to_owned(), format));
            let (path, proxy) = (path.to_owned(), proxy.clone());
            thread::spawn(move || {
                let listing = crate::archive::list(&path, format);
                let target = crate::archive::target_name(&path);
                let _ = proxy.send_event(Event::ArchiveListed(path, listing, target));
            });
        }
        ViewKind::Pdf => {
            let pages = proxy.map(|(path, job, page)| Event::PdfPage(path, job, page));
            let opened = crate::pdf::open(path, pages);
            let _ = proxy.send_event(Event::PdfOpened(path.to_owned(), opened));
        }
        ViewKind::Video | ViewKind::Text => {}
    }
}

/// Ответ `Loaded` о файле, который читает поток открытия: уходит ровно один раз, а поток,
/// упавший до ответа, отвечает ошибкой при раскрутке. Без ответа работа `Opening` висела бы,
/// и клавиши правки ждали бы файла вечно.
struct Answer(Option<(PathBuf, super::Proxy)>);

impl Answer {
    fn send(&mut self, loaded: Result<Buffer, (PathBuf, String)>) {
        if let Some((_, proxy)) = self.0.take() {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Loaded(loaded));
        }
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        if let Some((path, _)) = &self.0 {
            let failure = format!(
                "{}: файл не прочитан, чтение остановилось с ошибкой",
                path.display()
            );
            self.send(Err((path.clone(), failure)));
        }
    }
}

/// Кадр-превью и сведения о видео `path`; `read` - файл прочитался. Событие `Video` приходит
/// на каждое чтение видео: оно закрывает работу `Framing`.
fn read_frame(path: PathBuf, read: bool, proxy: &super::Proxy) {
    let (frame, info) = match read.then(|| crate::video::open(&path)) {
        Some(Ok((frame, info))) => (Ok(frame), info),
        Some(Err(error)) => (Err(error), String::new()),
        None => (Err(String::new()), String::new()),
    };
    let _ = proxy.send_event(Event::Video(path, frame, info));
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

pub(super) fn read(dir: &Path) -> io::Result<Vec<Entry>> {
    fs::read_dir(dir)?
        .map(|entry| {
            let entry = entry?;

            Ok(Entry {
                name: entry.file_name(),
                // Ссылка на каталог раскрывается как каталог.
                dir: entry.path().is_dir(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_ends_even_when_the_reading_thread_falls() {
        let (mut app, events) = crate::app::tests::headless();
        app.begin(Work::Opening);
        let path = PathBuf::from("/p/broken.png");
        let proxy = app.proxy.clone();
        let fallen = thread::spawn(move || {
            let _answer = Answer(Some((path, proxy)));
            panic!("разборщик упал");
        });
        assert!(fallen.join().is_err());
        let event = events.recv().unwrap();
        assert!(matches!(&event, Event::Loaded(Err((path, _))) if path.ends_with("broken.png")));
        assert_eq!(super::super::finished(&event), Some(Work::Opening));
        assert!(app.busy.finish(Work::Opening));
        assert!(!app.opening());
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
