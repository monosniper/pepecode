//! Проект: открытие и смена, недавние проекты, заголовок окна, диалог выбора папки, запуск
//! второго окна.

pub(crate) mod places;
pub(crate) mod rescue;
pub(crate) mod rescue_files;
pub(crate) mod session;
pub(crate) mod welcome;

use crate::app::{ChromeEvent, ProjectEvent};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use crate::infra::util::{STATE, read_regular};
use crate::text::{Phrase, Text, t};
use crate::{
    app::{App, Event},
    chrome::status::BackgroundWork,
};

/// Сколько недавних проектов помнит редактор.
const RECENT: usize = 20;

impl App {
    /// Читает список недавних проектов в фоновом потоке; он приходит событием `Recent`.
    pub(crate) fn recall(&self) {
        let proxy = self.proxy.clone();
        proxy.spawn(move || {
            let home = crate::platform::home().unwrap_or_default();
            let recent = recent().into_iter().filter(|path| path.is_dir());
            let recent = recent.map(|path| {
                let label = crate::infra::dirs::shorten_home(&path, &home);

                (path, label)
            });
            Event::Project(ProjectEvent::Recent(recent.collect()))
        });
    }

    /// Открыть проект в этом окне (меню проекта, стартовый экран, диалог выбора папки) -
    /// единственная точка. Несохранённые правки сначала сохраняют: вкладки прежнего проекта
    /// закрываются.
    pub(crate) fn switch_project(&mut self, root: PathBuf) {
        if self.tabs.any_dirty() {
            return self.show_notice(t(Text::SaveBeforeProject).into());
        }
        self.keep(crate::project::session::SaveTiming::Now);
        let all: Vec<PathBuf> = (self.tabs.iter())
            .map(|editor| editor.buffer().path().to_owned())
            .collect();
        self.drop_tabs(&all);
        self.tabs.reset_panes();
        self.hide_listing();
        self.close_setup();
        self.history.clear();
        self.painter.forget_rows();
        self.open_project(root);
    }

    /// Открывает проект в этом окне и запоминает его среди недавних.
    pub(crate) fn open_project(&mut self, root: PathBuf) {
        log!("проект {}", root.display());
        // Сервер живёт, пока открыт проект: закрытие последней вкладки языка его не
        // останавливает, иначе следующий файл ждал бы полной индексации заново.
        // Итоги своих проверок снимаются до остановки серверов: она сводит замечания заново.
        self.lang.forget_checks();
        self.stop_servers();
        self.find.forget_project();
        self.files.open_project(root.clone());
        self.show_panel();
        self.split.project = true;
        self.list(root.clone(), false);
        self.session.session_read = false;
        self.session.forget_places();
        self.recall_session();
        self.recall_rescued();
        self.heads();
        self.git_status();
        // Свои проверки проходят по области из настроек.
        self.check_scope();
        self.survey_project();
        self.session
            .rewrite_recent(move |listed| promote(&root, listed));
        if let Some(surface) = &self.surface {
            surface.window().set_title(&self.files.title());
        }
        self.point();
        self.update_cursor_icon();
        self.redraw();
    }

    /// Убирает проект `root` из списка недавних - единственная точка (крестик строки, Delete,
    /// пункт меню). Текущий проект не убирается, папка не трогается, файл списка пишется сразу.
    /// Выбор стартового экрана и меню проекта встаёт на соседнюю строку.
    pub(crate) fn forget_recent(&mut self, root: &Path) {
        let recent = &mut self.session.recent;
        let Some(index) = recent.iter().position(|(path, _)| path == root) else {
            return;
        };
        if root == self.files.tree().root() {
            return;
        }
        recent.remove(index);
        // Строка 0 стартового экрана - "Открыть папку", проекты - с первой.
        let picked = &mut self.session.picked;
        if *picked > index + 1 {
            *picked -= 1;
        }
        *picked = (*picked).min(recent.len());
        self.reload_project_menu();
        let root = root.to_owned();
        self.session
            .rewrite_recent(move |listed| without(&root, listed));
        self.redraw();
    }

    /// Надписи кнопок заголовка: имя проекта и текущая ветка, в окне просмотра - что
    /// просматривается. Без проекта кнопок нет.
    pub(crate) fn heading(&self) -> (String, String) {
        let Some(name) = self
            .files
            .tree()
            .root()
            .file_name()
            .filter(|_| self.files.has_project())
        else {
            return (String::new(), String::new());
        };
        let branch = match (self.review.label(), self.review.base().is_some()) {
            (Some(label), true) => label.to_owned(),
            _ => self.review.head().to_owned(),
        };

        (name.to_string_lossy().into_owned(), branch)
    }

    /// Показывает системный диалог выбора папки; ответ приходит событием `Chosen`.
    pub(crate) fn choose(&mut self) {
        if std::mem::replace(&mut self.session.choosing, true) {
            return;
        }
        self.begin(BackgroundWork::Choosing);
        let (chooser, proxy) = (self.session.chooser.clone(), self.proxy.clone());
        proxy.spawn(move || Event::Project(ProjectEvent::Chosen(chooser.ask())));
    }

    /// Ответ диалога выбора папки: со стартового экрана проект открывается в этом окне,
    /// при открытом проекте - в новом.
    pub(crate) fn chosen(&mut self, chosen: Result<Option<PathBuf>, String>) {
        self.session.choosing = false;
        match chosen {
            Ok(Some(root)) if !self.files.has_project() => self.switch_project(root),
            Ok(Some(root)) => self.launch(root, None, None),
            Ok(None) => {}
            Err(error) => self.fail(error),
        }
    }

    /// Запускает ещё одно окно редактора с проектом `root`; `base` - ревизия, от которой
    /// в нём показываются изменения, `label` - подпись просматриваемого. Ошибка приходит событием
    /// `Failed`.
    pub(crate) fn launch(&self, root: PathBuf, base: Option<String>, label: Option<String>) {
        let proxy = self.proxy.clone();
        crate::infra::guard::spawn("запуск окна", move || {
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
                Ok(status) => Phrase::SecondWindowFailed(&status).to_string(),
                Err(error) => Phrase::WindowNotOpened(&error).to_string(),
            };
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Chrome(ChromeEvent::Failed(failure)));
        });
    }
}

/// Файл со списком недавних проектов: по пути в строке, последний открытый первым. Тесты
/// его не читают и не пишут.
fn store() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(crate::platform::state()?.join("recent"))
}

/// Проект, открытый последним, если его каталог ещё на месте. Читает диск: вызывается
/// при запуске, до создания окна.
pub(crate) fn last() -> Option<PathBuf> {
    recent().into_iter().next().filter(|root| root.is_dir())
}

fn recent() -> Vec<PathBuf> {
    let listed = store().and_then(|store| read_regular(&store, STATE).ok());

    parse(&listed.unwrap_or_default())
}

fn parse(listed: &[u8]) -> Vec<PathBuf> {
    let lines = listed.split(|&byte| byte == b'\n');

    lines
        .filter(|line| !line.is_empty())
        .map(|line| crate::platform::os_str(line).into())
        .collect()
}

/// Переписывает файл недавних `store`: `change` получает прежний список и отдаёт новый.
fn rewrite(store: &Path, change: impl FnOnce(&[u8]) -> Vec<u8>) -> io::Result<()> {
    let listed = read_regular(store, STATE).unwrap_or_default();
    if let Some(directory) = store.parent() {
        fs::create_dir_all(directory)?;
    }

    crate::files::save::replace(store, |writer| writer.write_all(&change(&listed)))
}

/// Список недавних проектов без `root`.
fn without(root: &Path, listed: &[u8]) -> Vec<u8> {
    let mut kept = Vec::new();
    for path in parse(listed).into_iter().filter(|path| path != root) {
        kept.extend(crate::platform::bytes(path.as_os_str()));
        kept.push(b'\n');
    }

    kept
}

/// Список недавних проектов с `root` на первом месте, не длиннее `RECENT`. Путь с переводом
/// строки в список не попадает: он разбил бы его.
fn promote(root: &Path, listed: &[u8]) -> Vec<u8> {
    let root = crate::platform::bytes(root.as_os_str());
    if root.contains(&b'\n') {
        return listed.to_vec();
    }
    let rest = parse(listed)
        .into_iter()
        .filter(|path| crate::platform::bytes(path.as_os_str()) != root);
    let mut promoted = root.to_vec();
    for path in rest.take(RECENT - 1) {
        promoted.push(b'\n');
        promoted.extend(crate::platform::bytes(path.as_os_str()));
    }
    promoted.push(b'\n');

    promoted
}

impl crate::project::session::Session {
    /// Переписывает файл недавних: `change` получает прежний список и отдаёт новый. Запись
    /// встаёт в цепочку записей сеанса: две правки подряд не читают один и тот же прежний
    /// список. Ошибка записи работе не мешает.
    pub(crate) fn rewrite_recent(
        &mut self,
        change: impl FnOnce(&[u8]) -> Vec<u8> + Send + 'static,
    ) {
        let previous = self.writer.take();
        self.writer = Some(crate::infra::guard::spawn(
            "недавние проекты",
            move || {
                if let Some(previous) = previous {
                    let _ = previous.join();
                }
                if let Some(store) = store() {
                    let _ = rewrite(&store, change);
                }
            },
        ));
    }
}

impl App {
    /// Событие проекта: недавние, выбор папки, прошлый сеанс, сохранённое после сбоя.
    pub(crate) fn on_project(&mut self, event: ProjectEvent) {
        match event {
            ProjectEvent::Recent(recent) => {
                self.session.recent_read(recent);
                self.redraw();
            }
            ProjectEvent::Chosen(chosen) => self.chosen(chosen),
            ProjectEvent::SessionRead(resume) => self.resume(resume),
            ProjectEvent::RescueFound(root, found) => self.rescue_found(&root, found),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_switch_keeps_the_width_of_the_shown_panel() {
        let (mut app, _events) = crate::app::tests::headless();
        let dir = std::env::temp_dir();
        app.switch_project(dir.clone());
        app.split.panel = 400.0;
        app.switch_project(dir.clone());
        assert_eq!(app.split.panel, 400.0);
        app.flip_panel();
        app.switch_project(dir);
        assert_eq!(app.split.panel, 400.0);
    }

    #[test]
    fn chosen_folder_opens_through_the_project_switch() {
        let (mut app, _events) = crate::app::tests::with_tab("unsaved.txt", "a\n");
        app.tabs[0].apply(pepe_core::Command::Insert("b".into()));
        app.chosen(Ok(Some(PathBuf::from("/pepe-chosen"))));
        // Несохранённое не теряется: смена проекта отказывает, как из меню проекта.
        assert!(!app.files.has_project());
        assert_eq!(app.tabs.len(), 1);
    }

    /// Окно без проекта со стартовым экраном недавних `/a`, `/b`, `/c`; выбран `/b`.
    fn welcome() -> super::App {
        let (mut app, _events) = crate::app::tests::headless();
        app.session.recent = ["/a", "/b", "/c"]
            .map(|path| (PathBuf::from(path), path.to_owned()))
            .into();
        app.session.picked = 2;

        app
    }

    fn listed(app: &super::App) -> Vec<&Path> {
        (app.session.recent.iter())
            .map(|(path, _)| path.as_path())
            .collect()
    }

    #[test]
    fn recent_project_is_forgotten_the_same_way_by_every_path() {
        use crate::paint::{Target, WelcomeSpot};
        use winit::keyboard::{Key, NamedKey, NativeKeyCode, PhysicalKey};
        let physical = PhysicalKey::Unidentified(NativeKeyCode::Unidentified);
        let key =
            |app: &mut super::App, named| app.menu_key(&Key::Named(named), None, (physical, false));
        // Пункт меню по правой кнопке: Enter или Delete.
        fn menu(app: &mut super::App, named: NamedKey) {
            app.mouse.set_hot(Target::Welcome(WelcomeSpot::Recent(1)));
            app.recent_menu();
            let physical = PhysicalKey::Unidentified(NativeKeyCode::Unidentified);
            app.menu_key(&Key::Named(named), None, (physical, false));
        }
        let welcome_paths: [fn(&mut super::App); 4] = [
            // Крестик строки.
            |app| {
                app.mouse.set_hot(Target::Welcome(WelcomeSpot::Forget(1)));
                app.welcome_click();
            },
            // Delete на выбранной строке.
            super::App::forget_picked,
            |app| menu(app, NamedKey::Enter),
            |app| menu(app, NamedKey::Delete),
        ];
        for forget in welcome_paths {
            let mut app = welcome();
            forget(&mut app);
            assert_eq!(listed(&app), [Path::new("/a"), Path::new("/c")]);
            // Выбор - на соседней строке.
            assert_eq!(app.session.picked, 2);
            assert!(app.chrome.menu().is_none());
        }
        // Меню проекта: Delete и крестик строки, меню остаётся открытым со своими строками.
        for delete in [true, false] {
            let mut app = welcome();
            app.files.open_project(PathBuf::from("/x"));
            let (rows, projects) = app.project_rows();
            let mut menu = crate::chrome::menu::Menu::new(
                (0.0, 0.0),
                rows,
                crate::chrome::menu::Kind::Projects(projects),
            );
            menu.picked = 1;
            app.show_menu(menu);
            match delete {
                true => key(&mut app, NamedKey::Delete),
                false => app.forget_menu_row(1),
            }
            assert_eq!(listed(&app), [Path::new("/a"), Path::new("/c")]);
            let menu = app.chrome.menu().unwrap();
            assert_eq!((menu.count(), menu.picked), (3, 1));
            // Delete на строке "Открыть папку…" ничего не убирает.
            app.chrome.menu_mut().unwrap().picked = 2;
            key(&mut app, NamedKey::Delete);
            assert_eq!(listed(&app).len(), 2);
        }
    }

    #[test]
    fn current_project_stays_and_last_row_passes_the_pick_up() {
        let mut app = welcome();
        app.files.open_project(PathBuf::from("/b"));
        app.forget_recent(Path::new("/b"));
        assert_eq!(listed(&app).len(), 3);
        app.files.open_project(PathBuf::new());
        app.session.picked = 3;
        app.forget_recent(Path::new("/c"));
        assert_eq!(app.session.picked, 2);
        app.forget_picked();
        app.forget_picked();
        assert_eq!(listed(&app), Vec::<&Path>::new());
        assert_eq!(app.session.picked, 0);
    }

    #[test]
    fn forgotten_project_leaves_the_recent_file() {
        let dir = crate::infra::util::TempDir::new("recent");
        let store = dir.join("state/recent");
        rewrite(&store, |listed| promote(Path::new("/a"), listed)).unwrap();
        rewrite(&store, |listed| promote(Path::new("/b"), listed)).unwrap();
        rewrite(&store, |listed| without(Path::new("/a"), listed)).unwrap();
        assert_eq!(fs::read(&store).unwrap(), b"/b\n");
        assert_eq!(without(Path::new("/c"), b"/a\n/b\n"), b"/a\n/b\n");
        assert_eq!(without(Path::new("/a"), b"/a\n"), b"");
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
