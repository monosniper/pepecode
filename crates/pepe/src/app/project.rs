use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    thread,
    time::Instant,
};

use pepe_core::{Buffer, Cursor, Editor, Entry};
use winit::{
    event::MouseScrollDelta,
    keyboard::{Key, NamedKey},
};

use super::files::stamp;
use super::{App, Ask, Event, Work, layout, reveal, scale};
use crate::{paint, picture, settings};

/// Сколько мест помнит история переходов.
const HISTORY: usize = 100;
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
        thread::spawn(move || {
            let listed = match read(&dir) {
                Err(_) if quiet => Ok(Vec::new()),
                listed => listed.map_err(|error| format!("{}: {error}", dir.display())),
            };
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Listed(dir, listed));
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
                if proxy.send_event(Event::Listed(dir, Ok(listed))).is_err() {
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
            None => self.say("не найден каталог настроек: не задан HOME".into()),
        }
    }

    /// Показывает файл во вкладке, читая его в фоновом потоке; несуществующий файл сначала
    /// создаётся с текстом `template`.
    pub(super) fn load(&mut self, path: PathBuf, template: Option<String>) {
        if let Some(index) = self.tab_of(&path) {
            return self.activate(index);
        }
        self.begin(Work::Opening);
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            let created = template.map_or(Ok(()), |template| create(&path, &template));
            let known = stamp(&path);
            // Канал или устройство читались бы без конца, и клавиши ждали бы файла вечно.
            let regular = created.and_then(|()| match fs::metadata(&path)?.is_file() {
                true => Ok(()),
                false => Err(io::Error::other("не обычный файл")),
            });
            let loaded = regular
                .and_then(|()| Buffer::open(&path))
                .map_err(|error| format!("{}: {error}", path.display()));
            // Отметка диска снята до чтения: изменение за время чтения будет замечено позже.
            let _ = proxy.send_event(Event::Stamped(path.clone(), known));
            // Картинка приходит раньше вкладки: вкладка встаёт уже с ней.
            if loaded.is_ok() && picture::is_picture(&path) {
                let pictured = Event::Pictured(path.clone(), picture::open(&path));
                let _ = proxy.send_event(pictured);
            }
            if let (true, Some(format)) = (loaded.is_ok(), crate::archive::format(&path)) {
                let _ = proxy.send_event(Event::ArchiveOpened(path.clone(), format));
                let (path, proxy) = (path.clone(), proxy.clone());
                thread::spawn(move || {
                    let listing = crate::archive::list(&path, format);
                    let target = crate::archive::target_name(&path);
                    let _ = proxy.send_event(Event::ArchiveListed(path, listing, target));
                });
            }
            if loaded.is_ok() && crate::video::is_video(&path) {
                let (path, proxy) = (path.clone(), proxy.clone());
                thread::spawn(move || {
                    let (picture, info) = match crate::video::open(&path) {
                        Ok((picture, info)) => (Ok(picture), info),
                        Err(error) => (Err(error), String::new()),
                    };
                    // Сведения ложатся в вид картинки: кадр приходит первым.
                    let _ = proxy.send_event(Event::Pictured(path.clone(), picture));
                    let _ = proxy.send_event(Event::Video(path, info));
                });
            }
            if loaded.is_ok() && crate::pdf::is_pdf(&path) {
                let opened = crate::pdf::open(&path, proxy.clone());
                let _ = proxy.send_event(Event::PdfOpened(path.clone(), opened));
            }
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Loaded(loaded));
        });
    }

    /// Прочитанный файл встаёт новой вкладкой; файл, уже открытый за время чтения, не дублируется.
    pub(super) fn show(&mut self, buffer: Buffer) {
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
        let index = self.tab_of(buffer.path()).unwrap_or_else(|| {
            self.tabs.push(Editor::new(buffer));
            self.highlight(self.tabs.len() - 1);
            self.blame(self.tabs.len() - 1);
            self.diff(self.tabs.len() - 1);

            self.tabs.len() - 1
        });
        // Первый открытый файл языка запускает его языковой сервер.
        if let Some(language) = self.language(index) {
            self.warm(language);
        }
        self.activate(index);
        self.land();
        // Файл открыт ради предпросмотра поиска: встаёт на найденное.
        self.place_peek();
        // Вкладки прошлого сеанса открываются в произвольном порядке: показанной остаётся та,
        // что была показана.
        if let Some(shown) = self
            .session
            .resumed
            .as_ref()
            .and_then(|shown| self.tab_of(shown))
        {
            self.history.traveling = true;
            self.activate(shown);
            self.history.traveling = false;
        }
        if !self.opening() {
            self.session.resumed = None;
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
        self.active = index;
        // Показанный файл сменяет экран настроек.
        self.setup = None;
        self.settle();
    }

    /// Запоминает показанное место, чтобы к нему можно было вернуться.
    pub(super) fn trace(&mut self) {
        // Переходы предпросмотра поиска по проекту в историю не попадают.
        let quiet = self.history.traveling || self.grepping();
        let Some(editor) = self.tabs.get(self.active).filter(|_| !quiet) else {
            return;
        };
        let place = (editor.buffer().path().to_owned(), editor.cursor());
        if self.history.back.last() != Some(&place) {
            self.history.back.push(place);
            self.history.forward.clear();
            // История не растёт без конца: самое давнее место забывается.
            if self.history.back.len() > HISTORY {
                self.history.back.remove(0);
            }
        }
    }

    /// Кнопки мыши "назад" и "вперёд", Alt+влево и Alt+вправо: возвращает к прошлому месту
    /// (`backward`) или к тому, с которого вернулись.
    pub(super) fn travel(&mut self, backward: bool) {
        let here = self
            .tabs
            .get(self.active)
            .map(|editor| (editor.buffer().path().to_owned(), editor.cursor()));
        let (from, to) = match backward {
            true => (&mut self.history.back, &mut self.history.forward),
            false => (&mut self.history.forward, &mut self.history.back),
        };
        // Место, на котором и так стоит курсор, пропускается.
        while from
            .last()
            .is_some_and(|place| Some(place) == here.as_ref())
        {
            from.pop();
        }
        let Some((path, cursor)) = from.pop() else {
            return;
        };
        to.extend(here);
        self.history.landing = Some((path.clone(), cursor));
        self.focus(false);
        self.history.traveling = true;
        match self.tab_of(&path) {
            Some(index) => {
                self.activate(index);
                self.land();
            }
            None => self.open_file(path),
        }
        self.history.traveling = false;
    }

    /// Открывает в этом окне другой проект. Несохранённые правки сначала сохраняют: вкладки
    /// прежнего проекта закрываются.
    pub(super) fn switch_project(&mut self, root: PathBuf) {
        if self.is_dirty() {
            return self.say(
                "есть несохранённые файлы: сохраните их (Ctrl+S) перед сменой проекта".into(),
            );
        }
        self.keep(true);
        while !self.tabs.is_empty() {
            self.forget(0);
        }
        self.active = 0;
        (self.find.listing, self.setup) = (false, None);
        self.history.back.clear();
        self.history.forward.clear();
        self.painter.forget();
        self.open_project(root);
    }

    /// Следующая (`step` 1) или предыдущая (-1) вкладка по кругу.
    pub(super) fn cycle(&mut self, step: isize) {
        let count = self.tabs.len() as isize;
        if count > 0 {
            self.activate((self.active as isize + step).rem_euclid(count) as usize);
        }
    }

    /// Закрывает вкладку; первое закрытие файла с несохранёнными правками только предупреждает.
    pub(super) fn close(&mut self, index: usize) {
        let Some(editor) = self.tabs.get(index) else {
            return;
        };
        let warned = index == self.active && self.notice.as_deref() == Some(TAB_UNSAVED);
        if editor.is_dirty() && !warned {
            self.activate(index);

            return self.say(TAB_UNSAVED.into());
        }
        self.forget(index);
        self.active = after_close(self.active, index, self.tabs.len());
        self.settle();
    }

    /// Убирает вкладку `index` и всё, что помнилось о её файле.
    pub(super) fn forget(&mut self, index: usize) {
        let closed = self.tabs.remove(index);
        let path = closed.buffer().path();
        self.file_ops.disk.remove(path);
        self.shut(path);
        self.hang_up(path);
        self.parsed.remove(path);
        self.defs.parents.retain(|(file, _), _| file != path);
        self.views.remove(path);
        self.file_ops.stamps.remove(path);
    }

    /// Показан другой файл: всё, что относилось к прежнему, сбрасывается.
    pub(super) fn settle(&mut self) {
        self.scroller.stop();
        self.sideways.stop();
        (self.mouse.dragging, self.mouse.grabbed, self.mouse.clicked) = (false, None, None);
        self.file_ops.doomed = None;
        // Поиск в прежнем файле закрывается вместе с его подсветкой.
        if self
            .find
            .prompt
            .as_ref()
            .is_some_and(|prompt| prompt.ask == Ask::Find)
        {
            self.dismiss();
        }
        // Гаснет только предупреждение о закрытии прежней вкладки: остальные сообщения ждут
        // действия пользователя.
        if self.notice.as_deref() == Some(TAB_UNSAVED) {
            self.notice = None;
        }
        self.guard.acted();
        self.shown = self.tabs.get(self.active).map_or(0.0, Editor::top);
        self.scrolled = None;
        self.mouse.hovered = self.over_bar();
        self.aim();
        self.painter.forget();
        let shown = self
            .tabs
            .get(self.active)
            .map(|editor| editor.buffer().path());
        let parsed = shown.and_then(|path| self.parsed.get(path));
        (self.painter).tint(parsed.and_then(|parsed| parsed.colors.clone()));
        let picture = shown.and_then(|path| self.picture_view(path));
        (self.painter).picture(picture.map(|view| std::sync::Arc::clone(&view.picture)));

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
        if at >= panel.saturating_sub(paint::line_height(scale)) as f64 {
            if self.mouse.hot == paint::Hover::Footer {
                self.open_setup(0);
            }
            return;
        }
        // Шапка возвращает дерево на место списка; над деревом она открывает список проектов,
        // а в окне просмотра - список изменённых файлов.
        let above = (self.head().len() * paint::line_height(scale)) as f64;
        if at < above {
            return match (
                std::mem::take(&mut self.find.listing),
                self.review.base.is_some(),
            ) {
                (true, _) => self.redraw(),
                (false, true) => self.review(true),
                (false, false) if at >= paint::line_height(scale) as f64 => self.ask(Ask::Checkout),
                (false, false) => self.project_menu(),
            };
        }
        let y = at - above;
        if self.find.listing {
            let row = (self.find.hits_scroll).row_at(y, paint::line_height(scale) as f64);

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
                if let Some(dir) = self.tree.toggle(row).map(Path::to_owned) {
                    self.list(dir, false);
                }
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
                NamedKey::Enter => self.open_hit(),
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

            // Сверху панели - шапка просмотра, внизу - кнопка настроек.
            let taken = (self.head().len() + 1) * paint::line_height(scale);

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

    /// Раскладывает вкладки по рядам под ширину окна и прокручивает их на `shift` рядов;
    /// `show` - ещё и настолько, чтобы показанная вкладка была видна.
    /// Возвращает, сдвинулись ли ряды.
    pub(super) fn slide_tabs(&mut self, shift: isize, show: bool) -> bool {
        let Some(surface) = &self.surface else {
            return false;
        };
        let window = surface.window();
        let scale = scale(window, self.split);
        // Ширина полосы вкладок от числа их рядов не зависит.
        let width = layout(window, self.split).tabs.width;
        let rows = self.painter.tab_rows(scale, &self.tabs, width);
        let page = rows.min(paint::TAB_ROWS);
        let show = show.then(|| (self.painter).tab_row(self.active, scale, &self.tabs, width));
        let top = tab_top(self.tab_top, shift, rows, page, show);
        self.split.tab_rows = page;

        std::mem::replace(&mut self.tab_top, top) != top
    }

    /// Нажатие в полосе вкладок: вкладка показывается, нажатие на её знак закрытия закрывает её.
    pub(super) fn tab(&mut self) {
        let Some(surface) = &self.surface else {
            return;
        };
        let scale = scale(surface.window(), self.split);
        let tabs = layout(surface.window(), self.split).tabs;
        let width = tabs.width;
        let point = (
            self.mouse.window.x - tabs.left as f64,
            self.mouse.window.y - tabs.top as f64,
        );
        let hit = (self.painter).tab_at(point, scale, &self.tabs, width, self.tab_top);
        self.focus(false);
        match hit {
            Some((index, true)) => self.close(index),
            Some((index, false)) => self.activate(index),
            None => {}
        }
    }

    /// Колесо или тачпад над панелью файлов прокручивают дерево.
    pub(super) fn roll(&mut self, delta: MouseScrollDelta, phase: winit::event::TouchPhase) {
        let wheel = self.wheel(delta, phase);
        let page = self.tree_page();
        let moved = match self.find.listing {
            true => (self.find.hits_scroll).wheel(
                wheel,
                self.find.hits.len(),
                page.floor().max(1.0) as usize,
            ),
            false => {
                let tree = &mut self.tree;
                (self.tree_glide).feed(wheel, std::time::Instant::now(), |lines| {
                    tree.scroll(lines, page)
                })
            }
        };
        if moved {
            self.redraw();
        }
    }

    /// Колесо или тачпад над вкладками прокручивают их по рядам: путь пальцев копится, пока
    /// не наберётся на ряд.
    pub(super) fn roll_tabs(&mut self, delta: MouseScrollDelta, phase: winit::event::TouchPhase) {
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

/// Показанная вкладка после закрытия вкладки `closed`, когда вкладок осталось `left`:
/// та же, что была, а после закрытия показанной - её правая соседка или последняя.
pub(super) fn after_close(active: usize, closed: usize, left: usize) -> usize {
    if closed < active || active == left {
        active.saturating_sub(1)
    } else {
        active
    }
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

/// История переходов и место, на которое встанет курсор открываемого файла.
#[derive(Default)]
pub(super) struct History {
    /// История переходов: места, к которым можно вернуться, и места, с которых вернулись.
    pub(super) back: Vec<(PathBuf, Cursor)>,
    pub(super) forward: Vec<(PathBuf, Cursor)>,
    /// Идёт переход по истории: он сам в неё не записывается.
    pub(super) traveling: bool,
    /// Файл и место в нём, на которое курсор встанет после открытия.
    pub(super) landing: Option<(PathBuf, Cursor)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_a_tab_keeps_the_shown_file_or_moves_to_its_neighbour() {
        // Закрыта вкладка левее и правее показанной: показан тот же файл.
        assert_eq!(after_close(2, 0, 3), 1);
        assert_eq!(after_close(1, 3, 3), 1);
        // Закрыта показанная: её место занимает правая соседка, у последней - левая.
        assert_eq!(after_close(1, 1, 3), 1);
        assert_eq!(after_close(3, 3, 3), 2);
        assert_eq!(after_close(0, 0, 0), 0);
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
