//! Проект: открытие и смена, недавние проекты, заголовок окна, диалог выбора папки, запуск
//! второго окна.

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

use super::{App, Event, Work};

/// Сколько недавних проектов помнит редактор.
const RECENT: usize = 20;

impl App {
    pub(super) fn has_project(&self) -> bool {
        !self.tree.root().as_os_str().is_empty()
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

    /// Открыть проект в этом окне (меню проекта, стартовый экран, диалог выбора папки) -
    /// единственная точка. Несохранённые правки сначала сохраняют: вкладки прежнего проекта
    /// закрываются.
    pub(super) fn switch_project(&mut self, root: PathBuf) {
        if self.is_dirty() {
            return self.say(
                "есть несохранённые файлы: сохраните их (Ctrl+S) перед сменой проекта".into(),
            );
        }
        self.keep(super::session::Keep::Now);
        let all: Vec<PathBuf> = (self.tabs.iter())
            .map(|editor| editor.buffer().path().to_owned())
            .collect();
        self.drop_tabs(&all);
        (self.active, self.panes.cut) = (0, None);
        (self.find.listing, self.setup.shown) = (false, None);
        self.history.clear();
        self.painter.forget_rows();
        self.open_project(root);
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
    fn chosen_folder_opens_through_the_project_switch() {
        let (mut app, _events) = crate::app::tests::with_tab("unsaved.txt", "a\n");
        app.tabs[0].apply(pepe_core::Command::Insert("b".into()));
        app.chosen(Ok(Some(PathBuf::from("/pepe-chosen"))));
        // Несохранённое не теряется: смена проекта отказывает, как из меню проекта.
        assert!(!app.has_project());
        assert_eq!(app.tabs.len(), 1);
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
