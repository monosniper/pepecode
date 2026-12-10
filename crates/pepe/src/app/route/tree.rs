//! Маршрутизация к панели файлов: дерево, клавиши и мышь в нём, показ и скрытие панели.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_ui::keys::Mods;
use winit::{
    event::{MouseScrollDelta, TouchPhase},
    keyboard::{Key, NamedKey},
};

use crate::{
    app::{App, Event, FileEvent, command},
    chrome::status::BackgroundWork,
    editor::{
        layout::{layout, scale},
        scroll::wheel_of,
    },
    files::files_panel::{SEEK_LEAD, read},
    files::tree_keys::TreeStep,
    keymap::pressed::Pressed,
    paint,
};

impl App {
    /// Читает каталог в фоновом потоке; содержимое приходит событием `Listed`.
    /// `quiet` - сверка с диском, о которой пользователь не просил: без подписи в строке
    /// статуса; каталог, который не читается, считается пустым.
    pub(crate) fn list(&mut self, dir: PathBuf, quiet: bool) {
        if !quiet {
            self.begin(BackgroundWork::Listing);
        }
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            let listed = match read(&dir) {
                Err(_) if quiet => Ok(Vec::new()),
                listed => listed.map_err(|error| format!("{}: {error}", dir.display())),
            };
            Event::File(FileEvent::Listed(dir, listed, !quiet))
        });
    }

    /// Перечитывает каталоги `dirs` одним фоновым потоком, молча: каждый приходит событием
    /// `Listed`.
    pub(crate) fn list_all(&mut self, dirs: Vec<PathBuf>) {
        if dirs.is_empty() {
            return;
        }
        let proxy = self.proxy.clone();
        crate::infra::guard::spawn("чтение каталогов", move || {
            for dir in dirs {
                let listed = read(&dir).unwrap_or_default();
                // Ошибка отправки означает, что цикл событий уже завершён.
                if proxy
                    .send_event(Event::File(FileEvent::Listed(dir, Ok(listed), false)))
                    .is_err()
                {
                    return;
                }
            }
        });
    }

    /// Нажатие в панели файлов: панель принимает клавиши, строка под указателем выбирается;
    /// каталог раскрывается или сворачивается, файл открывается. Шапка переключает дерево
    /// и список, кнопки в ней открывают меню нового и прячут панель; кнопка подвала открывает
    /// настройки, кнопка на полоске спрятанной панели возвращает её.
    pub(crate) fn pick(&mut self) {
        match self.parts.mouse.hovered_target() {
            paint::Target::Footer => self.open_setup(0),
            paint::Target::Head(paint::HeadSpot::Add) => self.add_menu(),
            paint::Target::Head(paint::HeadSpot::Hide) | paint::Target::Rail => self.flip_panel(),
            paint::Target::Head(paint::HeadSpot::Segment(0)) => self.close_listing(),
            paint::Target::Head(_) if self.parts.review.base().is_some() => {
                self.git(crate::vcs::Git::Review { list: true })
            }
            paint::Target::Row(row) if self.parts.find.listing() => {
                self.open_hit(row, self.parts.mouse.modifiers().shift_key());
            }
            paint::Target::Row(row) => {
                self.focus(true);
                let modifiers = self.parts.mouse.modifiers();
                match () {
                    _ if row >= self.parts.files.tree().nodes().len() => {}
                    _ if modifiers.control_key() => self.parts.files.toggle_mark(row),
                    _ if modifiers.shift_key() => self.parts.files.extend(row),
                    _ => self.press_row(row),
                }
                self.redraw();
            }
            _ => {}
        }
    }

    /// Раскрывает или сворачивает каталог в строке `row`; файл открывает и отдаёт клавиши ему.
    pub(crate) fn enter(&mut self, row: usize) {
        match self.parts.files.tree().nodes().get(row) {
            Some(node) if node.dir => {
                // Сворачиваемый каталог и раскрытые под ним уходят из дерева вместе с подписками.
                let nodes = &self.parts.files.tree().nodes()[row..];
                let folded: Vec<PathBuf> = match node.open {
                    true => (nodes.iter())
                        .take_while(|under| under.depth > node.depth || under.path == node.path)
                        .filter(|under| under.open)
                        .map(|under| under.path.clone())
                        .collect(),
                    false => Vec::new(),
                };
                if let Some(dir) = self.parts.files.fold(row) {
                    self.list(dir, false);
                }
                self.unwatch(&folded);
                // Свёрнутый каталог мог оставить область просмотра ниже последней строки.
                self.parts.files.stop_scroll();
                let page = self.tree_page();
                self.parts.files.scroll_rows(0.0, page);
            }
            Some(node) => self.open_file(node.path.clone()),
            None => {}
        }
    }

    /// Shift+Enter в дереве: выбранный файл открывается в соседней панели редактора.
    pub(crate) fn open_aside_picked(&mut self) {
        let node = (self.parts.files.tree().selected())
            .and_then(|row| self.parts.files.tree().nodes().get(row));
        if let Some(path) = node.filter(|node| !node.dir).map(|node| node.path.clone()) {
            self.go_aside(path, None, false);
        }
    }

    /// Клавиша, нажатая, пока клавиши принимает панель файлов: стрелки ходят по дереву,
    /// Enter раскрывает каталог или открывает файл, Escape возвращает клавиши редактору.
    pub(crate) fn browse(&mut self, pressed: &Pressed) {
        let (Key::Named(key), shift) = (&pressed.logical, pressed.mods.has(Mods::SHIFT)) else {
            return;
        };
        if self.parts.find.listing() {
            if self.hit_key(&Key::Named(*key), true) {
                return;
            }
            return match key {
                NamedKey::Enter => self.open_hit(self.parts.find.hit(), shift),
                NamedKey::Escape => self.close_listing(),
                _ => {}
            };
        }
        match key {
            NamedKey::Insert => return self.ask_create(false),
            NamedKey::F6 if shift => return self.ask_rename(),
            NamedKey::F2 => return self.ask_rename(),
            // Удержание Delete не считается вторым нажатием.
            NamedKey::Delete if pressed.repeat => return,
            NamedKey::Delete => return self.trash(),
            _ => {}
        }
        let page = self.tree_page().floor().max(1.0) as usize;
        let step = command!(self.files, |files, _| files.tree_key(*key, shift, page));
        match step.unwrap_or(TreeStep::Nothing) {
            TreeStep::Moved => {}
            TreeStep::Enter(row) => self.enter(row),
            TreeStep::Aside => return self.open_aside_picked(),
            TreeStep::Escape => self.focus(false),
            TreeStep::Nothing => return,
        }
        // Выбранная строка видна.
        self.parts.files.stop_scroll();
        let page = self.tree_page();
        self.parts.files.reveal(page, 0.0);
        self.parts.blink.restart();
        self.redraw();
    }

    /// Кнопка "−" в шапке панели файлов и кнопка "Файлы" на полоске: показанная панель прячется
    /// в полоску у края окна, спрятанная возвращается прежней ширины и принимает клавиши.
    pub(crate) fn flip_panel(&mut self) {
        match self.split.panel == 0.0 {
            true => self.split.panel = self.parts.files.restore_width(),
            false => self
                .parts
                .files
                .keep_width(std::mem::take(&mut self.split.panel)),
        }
        self.focus(self.split.panel != 0.0);
        self.redraw();
    }

    /// Alt+1: спрятанная панель файлов показывается и принимает клавиши, показанная - принимает
    /// клавиши, а уже принимающая их - прячется.
    pub(crate) fn toggle_panel(&mut self) {
        // Без проекта панели нет: показывать в ней нечего.
        if !self.parts.files.has_project() {
            return;
        }
        match self.split.panel == 0.0 || self.parts.files.browsing() {
            true => self.flip_panel(),
            false => self.focus(true),
        }
    }

    /// Показывает в дереве каталог или файл `path` проекта: панель показывается, каталоги над
    /// ним и он сам раскрываются, строка выбирается и видна выбранной и без фокуса панели,
    /// дерево прокручивается к ней, как только она появится.
    pub(crate) fn show_in_tree(&mut self, path: PathBuf) {
        let root = self.parts.files.tree().root().to_owned();
        if !self.parts.files.has_project() || path == root || !path.starts_with(&root) {
            return;
        }
        if self.parts.find.listing() {
            self.close_listing();
        }
        self.show_panel();
        let opened: HashSet<&Path> = (self.parts.files.tree().nodes().iter())
            .filter(|node| node.open)
            .map(|node| node.path.as_path())
            .collect();
        let dirs = (path.ancestors().skip(usize::from(!path.is_dir())))
            .take_while(|dir| *dir != root)
            .filter(|dir| !opened.contains(dir))
            .map(Path::to_owned)
            .collect::<Vec<_>>();
        self.parts.files.seek(path, dirs);
        self.unfold();
        self.seek_in_tree();
        self.redraw();
    }

    /// Раскрывает каталоги прошлого сеанса, которые уже есть в дереве.
    pub(crate) fn unfold(&mut self) {
        let rows = self.parts.files.take_unfolded();
        for row in rows {
            if let Some(dir) = self.parts.files.fold(row) {
                self.list(dir, true);
            }
        }
    }

    /// Каталог `dir` прочитан: его строки встают в дерево.
    pub(crate) fn dir_listed(&mut self, dir: PathBuf, entries: Vec<pepe_core::Entry>) {
        // Каталог свернули, пока он читался: дерево не изменилось.
        let Some(unread) = self.parts.files.listed(&dir, entries) else {
            return;
        };
        for dir in unread {
            self.list(dir, true);
        }
        // Показанный каталог отслеживается: его изменения сразу попадают в дерево.
        self.parts.files.watch(&dir);
        self.unfold();
        // Строк могло стать меньше, чем над областью просмотра дерева.
        self.parts.files.stop_scroll();
        let page = self.tree_page();
        self.parts.files.scroll_rows(0.0, page);
        self.seek_in_tree();
    }

    /// Спрятанная панель файлов показывается прежней ширины.
    pub(crate) fn show_panel(&mut self) {
        if self.split.panel == 0.0 {
            self.split.panel = self.parts.files.restore_width();
        }
    }

    /// Строка, которую показывают в дереве, появилась: дерево прокручивается к ней.
    pub(crate) fn seek_in_tree(&mut self) {
        if !self.parts.files.seek_reached() {
            return;
        }
        self.parts.files.stop_scroll();
        let page = self.tree_page();
        self.parts.files.reveal(page, SEEK_LEAD);
    }

    /// Число строк дерева, помещающихся в панель файлов.
    pub(crate) fn tree_page(&self) -> f64 {
        self.screen().map_or(0.0, |window| {
            let height = layout(window, self.split).panel.height;
            let scale = scale(window, self.split);
            // Сверху панели - шапка просмотра, внизу - подвал с кнопкой настроек.
            let taken = self.head_height(scale) + paint::footer_height(scale);

            paint::tree_page(height.saturating_sub(taken), scale)
        })
    }

    /// Клавиши переходят к панели файлов (`browsing`) или к редактору.
    pub(crate) fn focus(&mut self, browsing: bool) {
        if self.parts.files.set_browsing(browsing) {
            self.parts.blink.restart();
            self.redraw();
        }
    }

    /// Колесо или тачпад над панелью файлов прокручивают дерево.
    pub(crate) fn scroll_tree(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        let Some((_, scale)) = self.pane_frame() else {
            return;
        };
        // Путь пальцев переводится в строки дерева, а не кода.
        let wheel = wheel_of(delta, phase, paint::row_height(scale) as f64);
        let page = self.tree_page();
        let moved = match self.parts.find.listing() {
            true => {
                (self.parts.find).wheel_hits(wheel, Instant::now(), page.floor().max(1.0) as usize)
            }
            false => self.parts.files.wheel(wheel, Instant::now(), page),
        };
        if moved {
            self.redraw();
        }
    }
}
