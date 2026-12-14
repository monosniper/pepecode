//! Проект: открытие и смена, недавние проекты, заголовок окна, диалог выбора папки, запуск
//! второго окна.

mod menu;
pub(crate) mod msg;
pub(crate) mod places;
pub(crate) mod rescue;
pub(crate) mod rescue_files;
pub(crate) mod state;
pub(crate) mod welcome;

use crate::app::ChromeEvent;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use crate::app::{Event, Fx, Keep, Proxy, Reply};
use crate::infra::util::{STATE, read_regular};
use crate::session::msg::SessionMsg;
use crate::text::Phrase;

/// Сколько недавних проектов помнит редактор.
const RECENT: usize = 20;

/// Надписи кнопок заголовка: имя проекта и текущая ветка, в окне просмотра - что
/// просматривается. Без проекта кнопок нет.
pub(crate) fn heading(files: &crate::files::Files, review: &crate::vcs::Vcs) -> (String, String) {
    let root = files.tree().root();
    let Some(name) = root.file_name().filter(|_| files.has_project()) else {
        return (String::new(), String::new());
    };
    let branch = match (review.label(), review.base().is_some()) {
        (Some(label), true) => label.to_owned(),
        _ => review.head().to_owned(),
    };

    (name.to_string_lossy().into_owned(), branch)
}

/// Запускает ещё одно окно редактора с проектом `root`; `base` - ревизия, от которой в нём
/// показываются изменения, `label` - подпись просматриваемого. Ошибка приходит событием
/// `Failed`.
pub(crate) fn launch(proxy: Proxy, root: PathBuf, base: Option<String>, label: Option<String>) {
    // Команда берётся из запуска этого окна: путь к своему файлу пропадает после пересборки.
    // Завершившееся окно дожидается этот же поток.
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
}

/// Файл со списком недавних проектов в каталоге состояния `state`: по пути в строке,
/// последний открытый первым.
fn store(state: &Path) -> PathBuf {
    state.join("recent")
}

/// Проект, открытый последним, если его каталог ещё на месте. Читает диск: вызывается
/// при запуске, до создания окна.
pub(crate) fn last() -> Option<PathBuf> {
    let state = crate::platform::state();

    recent(state.as_deref())
        .into_iter()
        .next()
        .filter(|root| root.is_dir())
}

/// Недавние проекты из каталога состояния `state`.
pub(super) fn recent(state: Option<&Path>) -> Vec<PathBuf> {
    let listed = state.and_then(|state| read_regular(&store(state), STATE).ok());

    parse(&listed.unwrap_or_default())
}

pub(crate) fn parse(listed: &[u8]) -> Vec<PathBuf> {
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

    crate::files::disk::save::replace(store, |writer| writer.write_all(&change(&listed)))
}

/// Список недавних проектов без `root`.
pub(super) fn without(root: &Path, listed: &[u8]) -> Vec<u8> {
    let mut kept = Vec::new();
    for path in parse(listed).into_iter().filter(|path| path != root) {
        kept.extend(crate::platform::bytes(path.as_os_str()));
        kept.push(b'\n');
    }

    kept
}

/// Список недавних проектов с `root` на первом месте, не длиннее `RECENT`. Путь с переводом
/// строки в список не попадает: он разбил бы его.
pub(super) fn promote(root: &Path, listed: &[u8]) -> Vec<u8> {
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

/// Поток записи списка недавних в трассе.
const RECENT_THREAD: &str = "недавние проекты";

/// Правка списка недавних проектов.
#[derive(Debug)]
enum Recent {
    /// Открыт проект: он первый.
    Promote(PathBuf),
    /// Проект убран из списка.
    Forget(PathBuf),
}

impl Recent {
    fn apply(&self, listed: &[u8]) -> Vec<u8> {
        match self {
            Recent::Promote(root) => promote(root, listed),
            Recent::Forget(root) => without(root, listed),
        }
    }
}

impl crate::session::state::Session {
    /// Правка файла недавних: потоком, правки идут друг за другом - две подряд не читают один
    /// и тот же прежний список. Ошибка записи работе не мешает.
    fn rewrite_recent(&mut self, change: Recent, fx: &mut Fx<Self>) {
        self.recent_queue.push(change);
        if !self.recent_writing {
            self.spawn_recent(fx);
        }
    }

    /// Поток с накопившимися правками.
    fn spawn_recent(&mut self, fx: &mut Fx<Self>) {
        if self.recent_queue.is_empty() {
            return;
        }
        let changes = std::mem::take(&mut self.recent_queue);
        let store = self.state.as_deref().map(store);
        self.recent_writing = true;
        let job = move |reply: Reply<Self>| {
            if let Some(store) = store {
                let apply = |listed: Vec<u8>, change: &Recent| change.apply(&listed);
                let _ = rewrite(&store, |listed| changes.iter().fold(listed.to_vec(), apply));
            }
            reply.last(SessionMsg::RecentKept);
        };
        fx.stream(RECENT_THREAD, job, SessionMsg::RecentKept, Keep::JoinOnExit);
    }

    /// Поток записи недавних кончил: следующие правки.
    fn recent_kept(&mut self, fx: &mut Fx<Self>) {
        self.recent_writing = false;
        self.spawn_recent(fx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_switch_keeps_the_width_of_the_shown_panel() {
        use crate::layout::msg::{LayoutMsg, Sizing};

        let (mut app, _events) = crate::app::tests::headless();
        crate::app::harness::window(crate::app::component::Screen {
            width: 1280,
            height: 800,
            factor: 1.0,
            maximized: false,
        });
        let dir = std::env::temp_dir();
        let switch = |dir: &Path| crate::files::msg::FilesMsg::OpenProject(dir.to_owned());
        app.send(switch(&dir));
        // Граница у точки 409 окна: панель шириной 400 (зазор у границы - 9).
        let at = 409.0;
        app.send(LayoutMsg::Pull {
            sizing: Sizing::Panel,
            at,
        });
        let panel = |app: &crate::app::App| crate::app::tests::split(app).panel;
        assert_eq!(panel(&app), 400.0);
        app.send(switch(&dir));
        assert_eq!(panel(&app), 400.0);
        app.send(LayoutMsg::FlipPanel);
        app.send(switch(&dir));
        assert_eq!(panel(&app), 400.0);
    }

    #[test]
    fn chosen_folder_opens_through_the_project_switch() {
        let (mut app, _events) = crate::app::tests::with_tab("unsaved.txt", "a\n");
        crate::app::tests::tab_mut(&mut app, 0).apply(pepe_core::Command::Insert("b".into()));
        crate::app::tests::edited(&mut app, 0);
        let chosen = Some(PathBuf::from("/pepe-chosen"));
        app.project(msg::SessionMsg::Chosen {
            chosen,
            open: false,
        });
        // Несохранённое не теряется: смена проекта отказывает, как из меню проекта.
        assert!(!crate::app::tests::files(&app).has_project());
        assert_eq!(app.parts.panes.len(), 1);
    }

    /// Окно без проекта со стартовым экраном недавних `/a`, `/b`, `/c`; выбран `/b`.
    fn welcome() -> crate::app::App {
        welcome_in(None)
    }

    /// То же с открытым проектом `root`.
    fn welcome_in(root: Option<&str>) -> crate::app::App {
        let (mut app, _events) = crate::app::tests::headless();
        if let Some(root) = root {
            crate::app::tests::open_project(&mut app, PathBuf::from(root));
        }
        app.parts.session.recent = ["/a", "/b", "/c"]
            .map(|path| (PathBuf::from(path), path.to_owned()))
            .into();
        app.parts.session.picked = 2;

        app
    }

    /// Delete на выбранной строке стартового экрана.
    fn forget_picked(app: &mut crate::app::App) {
        app.project(msg::SessionMsg::WelcomeKey {
            act: Some(pepe_ui::keys::Act::RecentForget),
            repeat: false,
            fit: 10,
        });
    }

    fn listed(app: &crate::app::App) -> Vec<&Path> {
        (app.parts.session.recent.iter())
            .map(|(path, _)| path.as_path())
            .collect()
    }

    #[test]
    fn recent_project_is_forgotten_the_same_way_by_every_path() {
        use crate::paint::{Target, WelcomeSpot};
        let key = |app: &mut crate::app::App, named| crate::app::tests::press(app, named);
        // Пункт меню по правой кнопке: Enter или Delete.
        fn menu(app: &mut crate::app::App, named: &str) {
            let recent = Target::Welcome(WelcomeSpot::Recent(1));
            crate::app::tests::right_click(app, crate::paint::Zone::Pane, recent);
            crate::app::tests::press(app, named);
        }
        let welcome_paths: [fn(&mut crate::app::App); 4] = [
            // Крестик строки.
            |app| {
                app.parts
                    .mouse
                    .set_hot(Target::Welcome(WelcomeSpot::Forget(1)));
                app.project(msg::SessionMsg::WelcomeClick(
                    app.parts.mouse.hovered_target(),
                ));
            },
            // Delete на выбранной строке.
            forget_picked,
            |app| menu(app, "Enter"),
            |app| menu(app, "Delete"),
        ];
        for forget in welcome_paths {
            let mut app = welcome();
            forget(&mut app);
            assert_eq!(listed(&app), [Path::new("/a"), Path::new("/c")]);
            // Выбор - на соседней строке.
            assert_eq!(app.parts.session.picked, 2);
            assert!(app.parts.popup.menu().is_none());
        }
        // Меню проекта: Delete и крестик строки, меню остаётся открытым со своими строками.
        for delete in [true, false] {
            let mut app = welcome_in(Some("/x"));
            app.send(msg::SessionMsg::ProjectMenu { at: (0.0, 0.0) });
            app.parts.popup.pick_menu_row(1);
            match delete {
                true => key(&mut app, "Delete"),
                false => app.within(|parts| &mut parts.popup, |popup, fx| popup.forget(1, fx)),
            }
            assert_eq!(listed(&app), [Path::new("/a"), Path::new("/c")]);
            let menu = app.parts.popup.menu().unwrap();
            assert_eq!((menu.count(), menu.picked), (3, 1));
            // Delete на строке "Открыть папку…" ничего не убирает.
            app.parts.popup.pick_menu_row(2);
            key(&mut app, "Delete");
            assert_eq!(listed(&app).len(), 2);
        }
    }

    #[test]
    fn current_project_stays_and_last_row_passes_the_pick_up() {
        let mut app = welcome();
        let (root, current) = (Path::new(("/b", "/b").0), Path::new(("/b", "/b").1));
        let forget = |session: &mut state::Session, fx: &mut _| session.forget(root, current, fx);
        app.within(|parts| &mut parts.session, forget);
        assert_eq!(listed(&app).len(), 3);
        app.parts.session.picked = 3;
        let (root, current) = (Path::new(("/c", "").0), Path::new(("/c", "").1));
        let forget = |session: &mut state::Session, fx: &mut _| session.forget(root, current, fx);
        app.within(|parts| &mut parts.session, forget);
        assert_eq!(app.parts.session.picked, 2);
        forget_picked(&mut app);
        forget_picked(&mut app);
        assert_eq!(listed(&app), Vec::<&Path>::new());
        assert_eq!(app.parts.session.picked, 0);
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
