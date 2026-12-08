//! Проект: открытие и смена, недавние проекты, стартовый экран, сеанс проекта и окна.

use std::{
    collections::HashSet,
    env,
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

use pepe_core::Tree;
use winit::keyboard::{Key, NamedKey};

use super::{App, Event, Work};
use crate::{dialog::Chooser, paint};

/// Как часто редактор записывает размер окна и сеанс проекта, если они менялись.
pub(super) const KEEP: Duration = Duration::from_secs(2);

/// Когда записать окно и сеанс.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Keep {
    /// Не чаще раза в `KEEP`.
    Later,
    /// Сразу: сменился проект.
    Now,
    /// Сразу и дождаться записи: выход.
    Exit,
}
/// Сколько недавних проектов помнит редактор.
const RECENT: usize = 20;

impl App {
    pub(super) fn has_project(&self) -> bool {
        !self.tree.root().as_os_str().is_empty()
    }

    /// На месте редактора стартовый экран: нет ни проекта, ни открытых файлов.
    pub(super) fn is_welcome(&self) -> bool {
        !self.has_project() && self.tabs.is_empty()
    }

    /// Читает список недавних проектов в фоновом потоке; он приходит событием `Recent`.
    pub(super) fn recall(&self) {
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            let home = crate::dirs::home().unwrap_or_default();
            let recent = recent().into_iter().filter(|path| path.is_dir());
            let recent = recent.map(|path| {
                let label = crate::dirs::shorten_home(&path, &home);

                (path, label)
            });
            Event::Recent(recent.collect())
        });
    }

    /// Открывает проект в этом окне и запоминает его среди недавних.
    pub(super) fn open_project(&mut self, root: PathBuf) {
        log!("проект {}", root.display());
        // Сервер живёт, пока открыт проект: закрытие последней вкладки языка его не
        // останавливает, иначе следующий файл ждал бы полной индексации заново.
        // Итоги своих проверок снимаются до остановки серверов: она сводит замечания заново.
        self.checks.checked.clear();
        self.checks.seen.clear();
        self.stop_servers();
        if let Some(watcher) = &mut self.watcher {
            watcher.clear();
            watcher.watch(&root);
        }
        self.find.forget_project();
        self.tree = Tree::new(root.clone());
        self.tree_glide.stop();
        (self.split.panel, self.split.project) = (self.kept, true);
        self.list(root.clone(), false);
        self.session.session_read = false;
        self.recall_session();
        self.heads();
        // Свои проверки проходят по области из настроек.
        self.check_scope();
        // Запись недавних встаёт в цепочку записей сеанса: две смены проекта подряд не читают
        // один и тот же прежний список. Ошибка записи работе не мешает.
        let previous = self.session.writer.take();
        self.session.writer = Some(thread::spawn(move || {
            if let Some(previous) = previous {
                let _ = previous.join();
            }
            let _ = remember(&root);
        }));
        if let Some(surface) = &self.surface {
            surface.window().set_title(&self.title());
        }
        self.point();
        self.aim();
        self.redraw();
    }

    /// Файл прошлого сеанса проекта в каталоге состояния: по файлу на корень проекта.
    fn session(&self) -> Option<PathBuf> {
        Some(
            crate::dirs::state()?
                .join("sessions")
                .join(session_name(self.tree.root())),
        )
    }

    /// Файл сеанса проекта и его текст: раскрытые каталоги, вкладки левой (`tab`) и правой
    /// (`side`) панели, показанная вкладка, показанная в другой панели, доля левой и спрятана ли
    /// панель файлов (`hidden`). Сеанса
    /// нет у окна просмотра ветки и пока прошлый сеанс не прочитан: его бы затёрло пустым.
    fn session_state(&self) -> Option<(PathBuf, Vec<u8>)> {
        let ready = self.has_project() && self.review.base.is_none() && self.session.session_read;
        let session = self.session().filter(|_| ready)?;
        // Путь пишется байтами; путь с переводом строки разбил бы файл и не пишется.
        let line = |kind: &str, path: &Path| {
            let bytes = path.as_os_str().as_bytes();
            let mut line = Vec::new();
            if !bytes.contains(&b'\n') {
                line.extend(kind.as_bytes());
                line.push(b' ');
                line.extend(bytes);
                line.push(b'\n');
            }
            line
        };
        let dirs = self
            .tree
            .nodes()
            .iter()
            .filter(|node| node.dir && node.open);
        let mut text: Vec<u8> = dirs.flat_map(|node| line("dir", &node.path)).collect();
        let len = self.tabs.len();
        for (kind, right) in [("tab", false), ("side", true)] {
            let span = self.panes.span(right, len);
            let paths = self.tabs[span].iter().map(|editor| editor.buffer().path());
            text.extend(paths.flat_map(|path| line(kind, path)));
        }
        let shown = [
            ("shown", Some(self.active)),
            ("other", self.panes.shown_other()),
        ];
        for (kind, index) in shown {
            let editor = index.and_then(|index| self.tabs.get(index));
            text.extend(
                editor
                    .into_iter()
                    .flat_map(|editor| line(kind, editor.buffer().path())),
            );
        }
        if self.panes.cut.is_some() {
            text.extend(format!("share {}\n", self.panes.share).into_bytes());
        }
        if self.split.panel == 0.0 {
            text.extend(b"hidden\n");
        }

        Some((session, text))
    }

    /// Запоминает, развёрнуто ли окно и какого оно размера, и сеанс проекта, если они изменились:
    /// следующий запуск начнёт с них. Пишет фоновый поток; в работе - не чаще раза в две
    /// секунды, при смене проекта - сразу, при выходе - сразу и с ожиданием записи: иначе
    /// процесс завершился бы раньше потока. Без событий с прошлой проверки (мигание курсора)
    /// отложенная проверка не ставится.
    pub(super) fn keep(&mut self, when: Keep) {
        let now = when != Keep::Later;
        self.session.keep_due =
            !now && self.session.touched && self.session.kept_at.elapsed() < KEEP;
        if self.session.keep_due || (!now && !self.session.touched) {
            return;
        }
        (self.session.kept_at, self.session.touched) = (Instant::now(), false);
        let window = self
            .surface
            .as_ref()
            .zip(crate::dirs::state())
            .map(|(surface, state)| {
                let (window, size) = (surface.window(), surface.window().inner_size());
                let kept = match window.is_maximized() {
                    true => b"maximized".to_vec(),
                    false => format!("{} {}", size.width, size.height).into_bytes(),
                };

                (state.join("window"), kept)
            });
        let files: Vec<(PathBuf, Vec<u8>)> =
            window.into_iter().chain(self.session_state()).collect();
        if files != self.session.written {
            self.session.written.clone_from(&files);
            // Записи идут друг за другом: каждая ждёт прежнюю.
            let previous = self.session.writer.take();
            self.session.writer = Some(thread::spawn(move || {
                if let Some(previous) = previous {
                    let _ = previous.join();
                }
                for (file, text) in files {
                    // Ошибка записи работе не мешает: окно и проект откроются как впервые.
                    let _ = file
                        .parent()
                        .map_or(Ok(()), fs::create_dir_all)
                        .and_then(|()| {
                            crate::save::replace(&file, |writer| writer.write_all(&text))
                        });
                }
            }));
        }
        if when == Keep::Exit
            && let Some(writer) = self.session.writer.take()
        {
            let _ = writer.join();
        }
    }

    /// Читает прошлый сеанс проекта в фоновом потоке; он приходит событием `Resumed`.
    fn recall_session(&self) {
        let Some(session) = self.session().filter(|_| self.review.base.is_none()) else {
            return;
        };
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            let text = fs::read(session).unwrap_or_default();
            let of = |kind: &str| {
                let paths = (text.split(|&byte| byte == b'\n'))
                    .filter_map(|line| line.strip_prefix(kind.as_bytes())?.strip_prefix(b" "));

                paths
                    .map(|path| PathBuf::from(OsStr::from_bytes(path)))
                    .collect::<Vec<_>>()
            };
            // Файл, которого с прошлого сеанса не стало, не открывается.
            let exist = |kind| of(kind).into_iter().filter(|path| path.is_file()).collect();
            let share = (text.split(|&byte| byte == b'\n'))
                .filter_map(|line| std::str::from_utf8(line.strip_prefix(b"share ")?).ok())
                .find_map(|share| share.trim().parse().ok());
            let hidden = text
                .split(|&byte| byte == b'\n')
                .any(|line| line == b"hidden");
            Event::Resumed(Resume {
                dirs: of("dir"),
                tabs: exist("tab"),
                sides: exist("side"),
                shown: of("shown").pop(),
                other: of("other").pop(),
                share,
                hidden,
            })
        });
    }

    /// Прошлый сеанс проекта прочитан: каталоги раскрываются по мере появления в дереве,
    /// вкладки открываются. Файл, открытый при запуске, остаётся показанным.
    pub(super) fn resume(&mut self, resume: Resume) {
        let Resume {
            dirs,
            mut tabs,
            sides,
            shown,
            other,
            share,
            hidden,
        } = resume;
        self.session.session_read = true;
        if hidden && self.split.panel != 0.0 {
            self.flip_panel();
        }
        self.session.unfold = dirs.into_iter().collect();
        self.unfold();
        let fresh = self.tabs.is_empty() && !self.opening();
        self.session.resumed = shown.filter(|_| fresh);
        // Раскладка панелей прошлого сеанса - только если окно ещё пустое.
        self.session.cut = (fresh && !sides.is_empty() && !tabs.is_empty()).then_some(tabs.len());
        self.session.other = other.filter(|_| fresh);
        if let Some(share) = share.filter(|_| fresh) {
            self.panes.share = f32::clamp(
                share,
                super::panes::SHARE_MIN,
                1.0 - super::panes::SHARE_MIN,
            );
        }
        tabs.extend(sides);
        self.session.order = tabs.clone();
        let how = super::jump::How {
            untraced: true,
            ..Default::default()
        };
        for path in tabs {
            self.go_to(path, None, how);
        }
    }

    /// Раскрывает каталоги прошлого сеанса, которые уже есть в дереве.
    pub(super) fn unfold(&mut self) {
        let closed = |node: &pepe_core::Node| node.dir && !node.open;
        let rows: Vec<usize> = (0..self.tree.nodes().len())
            .filter(|&row| {
                closed(&self.tree.nodes()[row])
                    && self.session.unfold.remove(&self.tree.nodes()[row].path)
            })
            .collect();
        for row in rows {
            if let Some(dir) = self.tree.toggle(row).map(Path::to_owned) {
                self.list(dir, true);
            }
        }
    }

    /// Надписи кнопок заголовка: имя проекта и текущая ветка, в окне просмотра - что
    /// просматривается. Без проекта кнопок нет.
    pub(super) fn heading(&self) -> (String, String) {
        let Some(name) = self.tree.root().file_name().filter(|_| self.has_project()) else {
            return (String::new(), String::new());
        };
        let branch = match (&self.review.label, self.review.base.is_some()) {
            (Some(label), true) => label.clone(),
            _ => self.review.head.clone(),
        };

        (name.to_string_lossy().into_owned(), branch)
    }

    /// Заголовок окна: имя каталога проекта.
    pub(super) fn title(&self) -> String {
        match self.tree.root().file_name() {
            Some(name) => format!("{} - PepeCode", name.to_string_lossy()),
            None => "PepeCode".into(),
        }
    }

    /// Показывает системный диалог выбора папки; ответ приходит событием `Chosen`.
    pub(super) fn choose(&mut self) {
        if std::mem::replace(&mut self.session.choosing, true) {
            return;
        }
        self.begin(Work::Choosing);
        let (chooser, proxy) = (self.session.chooser.clone(), self.proxy.clone());
        proxy.spawn(move || Event::Chosen(chooser.ask()));
    }

    /// Ответ диалога выбора папки: со стартового экрана проект открывается в этом окне,
    /// при открытом проекте - в новом.
    pub(super) fn chosen(&mut self, chosen: Result<Option<PathBuf>, String>) {
        self.session.choosing = false;
        match chosen {
            Ok(Some(root)) if !self.has_project() => self.switch_project(root),
            Ok(Some(root)) => self.launch(root, None, None),
            Ok(None) => {}
            Err(error) => self.fail(error),
        }
    }

    /// Клавиша на стартовом экране: стрелки двигают выбор по видимым строкам, Enter открывает
    /// выбранное.
    pub(super) fn greet(&mut self, key: &Key) {
        let Some((area, scale)) = self.pane_frame() else {
            return;
        };
        let fit = paint::welcome_fit(area.height, scale);
        // Окно могли уменьшить: выбор остаётся на видимой строке.
        let last = self.session.recent.len().min(fit);
        self.session.picked = self.session.picked.min(last);
        let shape = (last + 1, last + 1);
        match key {
            _ if let Some(picked) =
                super::keys::pick(key, self.session.picked, shape, true, |_| false) =>
            {
                self.session.picked = picked
            }
            Key::Named(NamedKey::Enter) => return self.accept(),
            _ => return,
        }
        self.redraw();
    }

    /// Запускает ещё одно окно редактора с проектом `root`; `base` - ревизия, от которой
    /// в нём показываются изменения, `label` - подпись просматриваемого. Ошибка приходит событием
    /// `Failed`.
    pub(super) fn launch(&self, root: PathBuf, base: Option<String>, label: Option<String>) {
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            // Команда берётся из запуска этого окна: путь к своему файлу пропадает после
            // пересборки. Завершившееся окно дожидается этот же поток.
            let command = env::args_os().next().unwrap_or_default();
            // Подпись идёт третьим аргументом: без ревизии она встала бы на её место.
            let label = label.filter(|_| base.is_some());
            let run = Command::new(command)
                .arg(root)
                .args(base)
                .args(label)
                .spawn();
            let failure = match run.and_then(|mut window| window.wait()) {
                Ok(status) if status.success() => return,
                Ok(status) => format!("второе окно завершилось с ошибкой: {status}"),
                Err(error) => format!("не удалось открыть окно: {error}"),
            };
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Failed(failure));
        });
    }

    /// Нажатие на стартовом экране открывает строку под указателем.
    pub(super) fn greet_click(&mut self) {
        if let paint::Target::Welcome(row) = self.mouse.hot
            && row <= self.session.recent.len()
        {
            self.session.picked = row;
            self.accept();
        }
    }

    /// Нажатие на пункт пустого редактора `item` (номер в `EMPTY_KEYS`): то же, что его
    /// сочетание.
    pub(super) fn empty_click(&mut self, item: usize) {
        match item {
            0 => self.ask(super::Ask::File),
            1 => self.ask(super::Ask::Grep),
            _ => {}
        }
    }

    /// Открывает выбранную строку стартового экрана: первая - диалог выбора папки,
    /// остальные - недавние проекты.
    fn accept(&mut self) {
        match self.session.picked.checked_sub(1) {
            Some(index) => self.switch_project(self.session.recent[index].0.clone()),
            None => self.choose(),
        }
    }
}

/// Файл со списком недавних проектов: по пути в строке, последний открытый первым.
fn store() -> Option<PathBuf> {
    Some(crate::dirs::state()?.join("recent"))
}

/// Проект, открытый последним, если его каталог ещё на месте. Читает диск: вызывается
/// при запуске, до создания окна.
pub(super) fn last() -> Option<PathBuf> {
    recent().into_iter().next().filter(|root| root.is_dir())
}

fn recent() -> Vec<PathBuf> {
    let listed = store().and_then(|store| fs::read(store).ok());

    parse(&listed.unwrap_or_default())
}

fn parse(listed: &[u8]) -> Vec<PathBuf> {
    let lines = listed.split(|&byte| byte == b'\n');

    lines
        .filter(|line| !line.is_empty())
        .map(|line| OsStr::from_bytes(line).into())
        .collect()
}

/// Ставит проект первым в списке недавних.
fn remember(root: &Path) -> io::Result<()> {
    let Some(store) = store() else {
        return Ok(());
    };
    let listed = fs::read(&store).unwrap_or_default();
    if let Some(directory) = store.parent() {
        fs::create_dir_all(directory)?;
    }

    crate::save::replace(&store, |writer| writer.write_all(&promote(root, &listed)))
}

/// Имя файла сеанса проекта `root`: путь с `%` вместо `/`. Длинное имя укорачивается и
/// дополняется хешем пути: имя файла не длиннее 255 байт.
fn session_name(root: &Path) -> OsString {
    let bytes: Vec<u8> = (root.as_os_str().as_bytes().iter())
        .map(|&byte| if byte == b'/' { b'%' } else { byte })
        .collect();
    if bytes.len() <= 200 {
        return OsString::from_vec(bytes);
    }
    let hash = crate::dirs::stable_hash(root.as_os_str().as_bytes());
    let mut name = bytes[bytes.len() - 180..].to_vec();
    name.extend(format!("-{hash:016x}").into_bytes());

    OsString::from_vec(name)
}

/// Список недавних проектов с `root` на первом месте, не длиннее `RECENT`. Путь с переводом
/// строки в список не попадает: он разбил бы его.
fn promote(root: &Path, listed: &[u8]) -> Vec<u8> {
    let root = root.as_os_str().as_bytes();
    if root.contains(&b'\n') {
        return listed.to_vec();
    }
    let rest = parse(listed)
        .into_iter()
        .filter(|path| path.as_os_str().as_bytes() != root);
    let mut promoted = root.to_vec();
    for path in rest.take(RECENT - 1) {
        promoted.push(b'\n');
        promoted.extend(path.as_os_str().as_bytes());
    }
    promoted.push(b'\n');

    promoted
}

/// Прочитанный сеанс проекта.
pub struct Resume {
    /// Раскрытые каталоги.
    pub(super) dirs: Vec<PathBuf>,
    /// Вкладки левой (при одной панели - единственной) и правой панели.
    pub(super) tabs: Vec<PathBuf>,
    pub(super) sides: Vec<PathBuf>,
    /// Показанная вкладка и показанная в другой панели.
    pub(super) shown: Option<PathBuf>,
    pub(super) other: Option<PathBuf>,
    /// Доля левой панели.
    pub(super) share: Option<f32>,
    /// Панель файлов спрятана в полоску.
    pub(super) hidden: bool,
}

/// Сеанс: чтение и запись сохранённого, недавние проекты и выбор проекта.
pub(super) struct Session {
    /// Прошлый сеанс проекта прочитан: нынешний можно записывать поверх.
    pub(super) session_read: bool,
    /// Последнее записанное состояние окна и сеанса (файл и текст) и время проверки.
    pub(super) written: Vec<(PathBuf, Vec<u8>)>,
    pub(super) kept_at: Instant,
    /// Проверка состояния отложена: с прошлой прошло слишком мало времени.
    pub(super) keep_due: bool,
    /// С прошлой проверки были события, кроме кадра: окно или сеанс могли измениться.
    pub(super) touched: bool,
    /// Каталоги, которые дерево раскроет, как только они появятся в нём: из прошлого сеанса.
    pub(super) unfold: HashSet<PathBuf>,
    /// Вкладка прошлого сеанса, которая станет показанной, когда его вкладки откроются.
    pub(super) resumed: Option<PathBuf>,
    /// Вкладки прошлого сеанса по порядку: прочитанная встаёт на своё место среди них.
    pub(super) order: Vec<PathBuf>,
    /// Сколько первых вкладок `order` - в левой панели; `None` - панель была одна.
    pub(super) cut: Option<usize>,
    /// Вкладка, показанная в другой панели прошлого сеанса.
    pub(super) other: Option<PathBuf>,
    /// Недавние проекты на стартовом экране: каталог и его подпись.
    pub(super) recent: Vec<(PathBuf, String)>,
    /// Выбранная строка стартового экрана: ноль - "Открыть папку", дальше недавние проекты.
    pub(super) picked: usize,
    pub(super) chooser: Chooser,
    /// Показан диалог выбора папки: второй не открывается.
    pub(super) choosing: bool,
    /// Поток последней записи окна, сеанса и недавних проектов.
    pub(super) writer: Option<thread::JoinHandle<()>>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            session_read: false,
            written: Vec::new(),
            kept_at: Instant::now(),
            keep_due: false,
            touched: false,
            unfold: HashSet::new(),
            resumed: None,
            order: Vec::new(),
            cut: None,
            other: None,
            recent: Vec::new(),
            picked: 0,
            chooser: Chooser::default(),
            choosing: false,
            writer: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_folder_opens_through_the_project_switch() {
        let (mut app, _events) = crate::app::tests::with_tab("unsaved.txt", "a\n");
        app.tabs[0].apply(pepe_core::Command::Insert("b".into()));
        app.chosen(Ok(Some(PathBuf::from("/pepe-chosen"))));
        // Несохранённое не теряется: смена проекта отказывает, как из меню проекта.
        assert!(!app.has_project());
        assert_eq!(app.tabs.len(), 1);
    }

    #[test]
    fn idle_window_sets_no_delayed_session_check() {
        let (mut app, _events) = crate::app::tests::headless();
        app.session.kept_at = Instant::now();
        app.keep(Keep::Later);
        assert!(!app.session.keep_due);
        app.session.touched = true;
        app.keep(Keep::Later);
        assert!(app.session.keep_due && app.session.touched);
        app.session.kept_at -= KEEP;
        app.keep(Keep::Later);
        assert!(!app.session.keep_due && !app.session.touched);
    }

    #[test]
    fn hidden_panel_comes_back_from_the_rail_and_the_session_keeps_it_hidden() {
        let (mut app, _events) = crate::app::tests::headless();
        app.tree = Tree::new(PathBuf::from("/p"));
        (app.split.panel, app.split.project) = (200.0, true);
        app.session.session_read = true;
        let hidden = |app: &App| {
            let (_, text) = app.session_state().expect("сеанс проекта");
            text.split(|&byte| byte == b'\n')
                .any(|line| line == b"hidden")
        };
        assert!(!hidden(&app));
        // "−" в шапке прячет панель, кнопка на полоске возвращает её прежней ширины.
        app.mouse.hot = paint::Target::Head(paint::HeadSpot::Hide);
        app.toggling(App::pick);
        assert_eq!((app.split.panel, app.kept), (0.0, 200.0));
        assert!(hidden(&app) && !app.browsing);
        app.mouse.hot = paint::Target::Rail;
        app.toggling(App::pick);
        assert_eq!(app.split.panel, 200.0);
        assert!(!hidden(&app) && app.browsing);
        // Сеанс, где панель была спрятана, прячет её снова.
        app.resume(Resume {
            dirs: Vec::new(),
            tabs: Vec::new(),
            sides: Vec::new(),
            shown: None,
            other: None,
            share: None,
            hidden: true,
        });
        assert_eq!((app.split.panel, app.kept), (0.0, 200.0));
    }

    #[test]
    fn session_name_keeps_short_paths_and_hashes_long_ones() {
        assert_eq!(session_name(Path::new("/home/a/p")), "%home%a%p");
        let deep = PathBuf::from(format!("/{}", "каталог/".repeat(40)));
        let name = session_name(&deep);
        assert!(name.len() <= 255, "{}", name.len());
        assert_ne!(name, session_name(&deep.join("x")));
    }

    #[test]
    fn opened_project_moves_to_the_top_of_the_recent_list() {
        let listed = promote(Path::new("/a"), b"");
        assert_eq!(listed, b"/a\n");
        let listed = promote(Path::new("/b"), &listed);
        assert_eq!(listed, b"/b\n/a\n");
        assert_eq!(promote(Path::new("/a"), &listed), b"/a\n/b\n");
        assert_eq!(parse(&listed), [Path::new("/b"), Path::new("/a")]);
        // Путь с переводом строки не запоминается.
        assert_eq!(promote(Path::new("/c\nd"), &listed), listed);

        let mut listed = Vec::new();
        for index in 0..RECENT + 5 {
            listed = promote(Path::new(&format!("/p{index}")), &listed);
        }
        let recent = parse(&listed);
        assert_eq!(recent.len(), RECENT);
        assert_eq!(recent[0], Path::new(&format!("/p{}", RECENT + 4)));
    }
}
