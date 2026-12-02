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

use super::{App, Event};
use crate::paint;

/// Сколько недавних проектов помнит редактор.
const RECENT: usize = 20;

impl App {
    /// Проект не открыт: на месте редактора стартовый экран.
    pub(super) fn is_welcome(&self) -> bool {
        self.tree.root().as_os_str().is_empty()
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
        self.tree = Tree::new(root.clone());
        self.split.panel = self.kept;
        self.list(root.clone());
        // Ошибка записи списка недавних проектов работе не мешает.
        thread::spawn(move || remember(&root));
        if let Some(surface) = &self.surface {
            surface.window().set_title(&self.title());
        }
        self.point();
        self.aim();
        self.redraw();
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
            Ok(Some(root)) if self.is_welcome() => self.open_project(root),
            Ok(Some(root)) => {
                if let Err(error) = launch(&root) {
                    self.say(format!("не удалось открыть окно: {error}"));
                }
            }
            Ok(None) => {}
            Err(error) => self.say(error),
        }
    }

    /// Клавиша на стартовом экране: стрелки двигают выбор, Enter открывает выбранное.
    pub(super) fn greet(&mut self, key: &Key) {
        match key {
            Key::Named(NamedKey::ArrowDown) => {
                self.picked = (self.picked + 1).min(self.recent.len())
            }
            Key::Named(NamedKey::ArrowUp) => self.picked = self.picked.saturating_sub(1),
            Key::Named(NamedKey::Enter) => return self.accept(),
            _ => return,
        }
        self.redraw();
    }

    /// Нажатие на стартовом экране открывает строку под указателем.
    pub(super) fn greet_click(&mut self) {
        let Some(surface) = &self.surface else {
            return;
        };
        let scale = surface.window().scale_factor() as f32;
        if let Some(row) = paint::welcome_row(self.pointer.y, scale)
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

/// Запускает ещё одно окно редактора с проектом `root`.
fn launch(root: &Path) -> io::Result<()> {
    let mut window = Command::new(env::current_exe()?).arg(root).spawn()?;
    // Завершившийся дочерний процесс должен быть дождан, иначе он висит в таблице процессов.
    thread::spawn(move || window.wait());

    Ok(())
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
    let state = env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    let state = state.or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".local/state")))?;

    Some(state.join("pepe/recent"))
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

    fs::write(store, promote(root, &listed))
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
