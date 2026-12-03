use std::{
    env,
    ffi::OsStr,
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
};

use pepe_core::Tree;
use winit::keyboard::{Key, NamedKey};

use super::{App, CHOOSING, Event, pane, scale};
use crate::{log, paint};

/// Как часто редактор записывает размер окна и сеанс проекта, если они менялись.
pub(super) const KEEP: std::time::Duration = std::time::Duration::from_secs(2);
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
        thread::spawn(move || {
            let home = env::var_os("HOME").map(PathBuf::from);
            let recent = recent().into_iter().filter(|path| path.is_dir());
            let recent = recent.map(|path| {
                let label = label(&path, home.as_deref());

                (path, label)
            });
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Recent(recent.collect()));
        });
    }

    /// Открывает проект в этом окне и запоминает его среди недавних.
    pub(super) fn open_project(&mut self, root: PathBuf) {
        log!("проект {}", root.display());
        // Сервер живёт, пока открыт проект: закрытие последней вкладки языка его не
        // останавливает, иначе следующий файл ждал бы полной индексации заново.
        self.stop_servers();
        if let Some(watcher) = &mut self.watcher {
            watcher.clear();
            watcher.watch(&root);
        }
        self.checked.clear();
        self.check_seen.clear();
        self.tree = Tree::new(root.clone());
        self.tree_glide.stop();
        self.split.panel = self.kept;
        self.list(root.clone(), false);
        self.session_read = false;
        self.recall_session();
        self.heads();
        // Свои проверки проходят по области из настроек.
        self.check_scope();
        // Ошибка записи списка недавних проектов работе не мешает.
        thread::spawn(move || remember(&root));
        if let Some(surface) = &self.surface {
            surface.window().set_title(&self.title());
        }
        self.point();
        self.aim();
        self.redraw();
    }

    /// Файл прошлого сеанса проекта в каталоге состояния: по файлу на корень проекта.
    fn session(&self) -> Option<PathBuf> {
        let name = self.tree.root().to_string_lossy().replace('/', "%");

        Some(log::state()?.join("sessions").join(name))
    }

    /// Файл сеанса проекта и его текст: раскрытые каталоги, вкладки и показанная вкладка. Сеанса
    /// нет у окна просмотра ветки и пока прошлый сеанс не прочитан: его бы затёрло пустым.
    fn session_state(&self) -> Option<(PathBuf, String)> {
        let ready = self.has_project() && self.base.is_none() && self.session_read;
        let session = self.session().filter(|_| ready)?;
        let line = |kind: &str, path: &Path| format!("{kind} {}\n", path.display());
        let dirs = self
            .tree
            .nodes()
            .iter()
            .filter(|node| node.dir && node.open);
        let mut text: String = dirs.map(|node| line("dir", &node.path)).collect();
        text.extend(
            self.tabs
                .iter()
                .map(|editor| line("tab", editor.buffer().path())),
        );
        text.extend(
            self.tabs
                .get(self.active)
                .map(|editor| line("shown", editor.buffer().path())),
        );

        Some((session, text))
    }

    /// Запоминает, развёрнуто ли окно и какого оно размера, и сеанс проекта, если они изменились:
    /// следующий запуск начнёт с них. В работе - не чаще раза в две секунды и в фоновом потоке;
    /// при выходе и смене проекта (`now`) - сразу и на месте: поток мог бы не успеть.
    pub(super) fn keep(&mut self, now: bool) {
        self.keep_due = !now && self.kept_at.elapsed() < KEEP;
        if self.keep_due {
            return;
        }
        self.kept_at = std::time::Instant::now();
        let window = self
            .surface
            .as_ref()
            .zip(log::state())
            .map(|(surface, state)| {
                let (window, size) = (surface.window(), surface.window().inner_size());
                let kept = match window.is_maximized() {
                    true => "maximized".to_owned(),
                    false => format!("{} {}", size.width, size.height),
                };

                (state.join("window"), kept)
            });
        let files: Vec<(PathBuf, String)> =
            window.into_iter().chain(self.session_state()).collect();
        if files == self.written {
            return;
        }
        self.written.clone_from(&files);
        let write = move || {
            for (file, text) in files {
                // Ошибка записи работе не мешает: окно и проект откроются как впервые.
                let _ = file
                    .parent()
                    .map_or(Ok(()), fs::create_dir_all)
                    .and_then(|()| fs::write(file, text));
            }
        };
        match now {
            true => write(),
            false => drop(thread::spawn(write)),
        }
    }

    /// Читает прошлый сеанс проекта в фоновом потоке; он приходит событием `Resumed`.
    fn recall_session(&self) {
        let Some(session) = self.session().filter(|_| self.base.is_none()) else {
            return;
        };
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            let text = fs::read_to_string(session).unwrap_or_default();
            let of = |kind: &str| {
                let paths = text
                    .lines()
                    .filter_map(|line| line.strip_prefix(kind)?.strip_prefix(' '));

                paths.map(PathBuf::from).collect::<Vec<_>>()
            };
            // Файл, которого с прошлого сеанса не стало, не открывается.
            let tabs = of("tab")
                .into_iter()
                .filter(|path| path.is_file())
                .collect();
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Resumed(of("dir"), tabs, of("shown").pop()));
        });
    }

    /// Прошлый сеанс проекта прочитан: каталоги раскрываются по мере появления в дереве,
    /// вкладки открываются. Файл, открытый при запуске, остаётся показанным.
    pub(super) fn resume(
        &mut self,
        dirs: Vec<PathBuf>,
        tabs: Vec<PathBuf>,
        shown: Option<PathBuf>,
    ) {
        self.session_read = true;
        self.unfold = dirs.into_iter().collect();
        self.unfold();
        self.resumed =
            shown.filter(|_| self.tabs.is_empty() && !self.busy.contains(&super::OPENING));
        tabs.into_iter().for_each(|path| self.open_file(path));
    }

    /// Раскрывает каталоги прошлого сеанса, которые уже есть в дереве.
    pub(super) fn unfold(&mut self) {
        let closed = |node: &pepe_core::Node| node.dir && !node.open;
        let rows: Vec<usize> = (0..self.tree.nodes().len())
            .filter(|&row| {
                closed(&self.tree.nodes()[row]) && self.unfold.remove(&self.tree.nodes()[row].path)
            })
            .collect();
        for row in rows {
            if let Some(dir) = self.tree.toggle(row).map(Path::to_owned) {
                self.list(dir, true);
            }
        }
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
        if std::mem::replace(&mut self.choosing, true) {
            return;
        }
        self.begin(CHOOSING);
        let (chooser, proxy) = (self.chooser.clone(), self.proxy.clone());
        thread::spawn(move || {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Chosen(chooser.ask()));
        });
    }

    /// Ответ диалога выбора папки: со стартового экрана проект открывается в этом окне,
    /// при открытом проекте - в новом.
    pub(super) fn chosen(&mut self, chosen: Result<Option<PathBuf>, String>) {
        self.choosing = false;
        match chosen {
            Ok(Some(root)) if !self.has_project() => self.open_project(root),
            Ok(Some(root)) => self.launch(root, None, None),
            Ok(None) => {}
            Err(error) => self.say(error),
        }
    }

    /// Клавиша на стартовом экране: стрелки двигают выбор по видимым строкам, Enter открывает
    /// выбранное.
    pub(super) fn greet(&mut self, key: &Key) {
        let Some(surface) = &self.surface else {
            return;
        };
        let window = surface.window();
        let fit = paint::welcome_fit(pane(window, self.split).height, scale(window, self.split));
        // Окно могли уменьшить: выбор остаётся на видимой строке.
        let last = self.recent.len().min(fit);
        self.picked = self.picked.min(last);
        match key {
            Key::Named(NamedKey::ArrowDown) => self.picked = (self.picked + 1).min(last),
            Key::Named(NamedKey::ArrowUp) => self.picked = self.picked.saturating_sub(1),
            Key::Named(NamedKey::Enter) => return self.accept(),
            _ => return,
        }
        self.redraw();
    }

    /// Запускает ещё одно окно редактора с проектом `root`; `base` - ревизия, от которой
    /// в нём показываются изменения, `label` - подпись просматриваемого. Ошибка приходит событием `Failed`.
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
        let Some(surface) = &self.surface else {
            return;
        };
        let window = surface.window();
        let (height, scale) = (pane(window, self.split).height, scale(window, self.split));
        if let Some(row) = paint::welcome_row(self.pointer.y, height, scale)
            && row <= self.recent.len()
        {
            self.picked = row;
            self.accept();
        }
    }

    /// Открывает выбранную строку стартового экрана: первая - диалог выбора папки,
    /// остальные - недавние проекты.
    fn accept(&mut self) {
        match self.picked.checked_sub(1) {
            Some(index) => self.open_project(self.recent[index].0.clone()),
            None => self.choose(),
        }
    }
}

/// Подпись проекта: путь с домашним каталогом, заменённым на "~".
fn label(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// Файл со списком недавних проектов: по пути в строке, последний открытый первым.
fn store() -> Option<PathBuf> {
    Some(log::state()?.join("recent"))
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

    // Запись через временный файл: второе окно не прочтёт список обрезанным.
    let draft = store.with_extension(std::process::id().to_string());
    let written =
        fs::write(&draft, promote(root, &listed)).and_then(|()| fs::rename(&draft, store));
    if written.is_err() {
        // Недописанный файл не остаётся рядом со списком.
        let _ = fs::remove_file(draft);
    }

    written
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

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn label_shortens_the_home_directory() {
        let home = Some(Path::new("/home/u"));

        assert_eq!(label(Path::new("/home/u/code/pepe"), home), "~/code/pepe");
        assert_eq!(label(Path::new("/srv/www"), home), "/srv/www");
        assert_eq!(label(Path::new("/srv/www"), None), "/srv/www");
    }
}
