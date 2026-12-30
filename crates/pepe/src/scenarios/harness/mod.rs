//! Помощники сценариев: окно с настоящим исполнителем и поддельной системой, которое получает сырой
//! ввод, как от пользователя.

mod fake_server;
mod fake_system;
mod input;
mod published;
mod switches;
mod words;

pub use fake_server::*;
pub use fake_system::*;
pub use input::*;
pub use published::*;

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use pepe_lib::{config::settings::Settings, files::untitled::is_untitled, lsp::registry};
use pepe_ui::text::{self, UiLanguage};

use crate::{
    config::{
        msg::ConfigMsg,
        view::{Language, SettingsFiles, ToolCommands},
    },
    disk::view::PendingWrite,
    exec::{
        ComponentCall, ComponentId, Exec,
        panic_injection::{self, InjectedPanic},
        view::{AreaId, EDITOR, FileQuestion, Place, PlaceId, Point, Project, WindowView},
        work::{FinishedWork, RunnableWork, SubscriptionId},
    },
    files::view::ExpandedFolders,
    panes::view::{ShownFiles, text_area},
    texts::view::Text,
    vcs::view::Repository,
};

/// Если работа не кончилась за столько кругов, она порождает сама себя.
pub const MAX_WORK_ROUNDS: usize = 5000;

pub const WIDTH: f64 = 800.0;
pub const HEIGHT: f64 = 400.0;

/// Настройки сценариев: включены только Rust и Python, а сервер Python запускается командой
/// `command`.
fn scenario_settings(command: &str) -> Box<Settings> {
    let mut settings = Box::new(Settings::default());
    settings.servers[Language::Python.module()].command = command.into();
    let enabled_modules = [Language::Rust, Language::Python].map(Language::module);
    settings.languages = std::array::from_fn(|module| enabled_modules.contains(&module));
    // Поддельный сервер ставит подсказку в начало каждого текста: она сдвинула бы точки, в которые
    // нажимают сценарии.
    settings.inlays = false;

    settings
}

pub struct Harness {
    pub exec: Exec,
    pub system: Arc<FakeSystem>,
    pub is_order_reversed: bool,
    /// Точка прошлого щелчка.
    last_press: Option<Point>,
}

/// Окно с фокусом, масштаб 1.
pub fn window(width: f64, height: f64) -> WindowView {
    WindowView {
        width,
        height,
        scale: 1.0,
        maximized: false,
        focused: true,
    }
}

/// Компоненты редактора без тестовых.
pub fn editor_components() -> impl Iterator<Item = ComponentId> {
    let is_probe = |component: &ComponentId| {
        [ComponentId::EchoProbe, ComponentId::ObserverProbe].contains(component)
    };

    ComponentId::ALL
        .iter()
        .copied()
        .filter(move |component| !is_probe(component))
}

/// Играет сценарий дважды: получатели и итоги работ идут в прямом порядке, затем в обратном. После
/// каждого раза проверяет `Harness::check`.
pub fn in_both_orders(files: &[(&str, &str)], scenario: impl Fn(&mut Harness)) {
    in_both_orders_from(
        |is_order_reversed| Harness::new(files, is_order_reversed),
        scenario,
    );
}

/// То же для окна, которого ещё не открыли: его открывает `Harness::begin`.
pub fn in_both_orders_not_started(files: &[(&str, &str)], scenario: impl Fn(&mut Harness)) {
    in_both_orders_from(
        |is_order_reversed| Harness::not_started(files, is_order_reversed),
        scenario,
    );
}

/// То же для окна, которое создаёт `create`: она получает, обратный ли порядок.
pub fn in_both_orders_from(create: impl Fn(bool) -> Harness, scenario: impl Fn(&mut Harness)) {
    for is_order_reversed in [false, true] {
        pepe_core::local_revisions(1);
        let mut h = create(is_order_reversed);
        scenario(&mut h);
        h.check();
    }
}

/// Принимает ли прогон нынешние итоги: `PEPE_ACCEPT=1`.
pub fn accepts_outcomes() -> bool {
    std::env::var_os("PEPE_ACCEPT").is_some_and(|value| value == "1")
}

impl Harness {
    pub fn new(files: &[(&str, &str)], is_order_reversed: bool) -> Self {
        Harness::with_dirs(files, &[], is_order_reversed)
    }

    /// Кроме файлов, в проекте есть пустые каталоги `dirs`.
    pub fn with_dirs(files: &[(&str, &str)], dirs: &[&str], is_order_reversed: bool) -> Self {
        let mut h = Harness::not_started(files, is_order_reversed);
        for dir in dirs {
            fs::create_dir(h.path(dir)).unwrap();
        }
        h.begin();

        h
    }

    /// Открывает окно; настройки и путь их файла приходят сразу.
    pub fn begin(&mut self) {
        self.exec.start();
        self.send_settings();
    }

    /// Настройки и путь их файла приходят в уже открытое окно.
    pub fn send_settings(&mut self) {
        self.exec
            .send(ConfigMsg::Settings(scenario_settings("pylsp")));
        let settings_file = self.settings_file();
        self.exec.send(ConfigMsg::SettingsPath {
            display_path: settings_file.display().to_string(),
            file: Some(settings_file),
            home: None,
        });
        self.settle();
    }

    /// Файл настроек сценария. Он лежит рядом с проектом, а не внутри.
    pub fn settings_file(&self) -> PathBuf {
        self.system.config_dir().join("settings.conf")
    }

    /// Окно, которое ещё не открыли: его открывает `begin`.
    pub fn not_started(files: &[(&str, &str)], is_order_reversed: bool) -> Self {
        Harness::with_project(
            Harness::folder(files),
            window(WIDTH, HEIGHT),
            is_order_reversed,
        )
    }

    /// Создаёт сценарию свой каталог с файлами `files`. Каталог состояния - рядом, с расширением
    /// `.state`.
    pub fn folder(files: &[(&str, &str)]) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir_name = format!("pepe-{}-{number}", std::process::id());
        let dir = std::env::temp_dir().join(dir_name);
        fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        dir
    }

    /// Окно `window` проекта `dir`. Его ещё не открыли.
    pub fn with_project(dir: PathBuf, window: WindowView, is_order_reversed: bool) -> Self {
        Harness::with_root(dir.clone(), dir, window, is_order_reversed)
    }

    /// Окно `window` с корнем проекта `root`; файлы сценария лежат в `dir`.
    pub fn with_root(
        dir: PathBuf,
        root: PathBuf,
        window: WindowView,
        is_order_reversed: bool,
    ) -> Self {
        panic_injection::inject(None);
        text::set_language(UiLanguage::Russian);
        let state = FakeState {
            capabilities: Some(default_capabilities()),
            ..FakeState::default()
        };
        let started_at = Instant::now();
        let system = Arc::new(FakeSystem {
            dir: dir.clone(),
            state_dir: dir.with_extension("state"),
            now: Mutex::new(started_at),
            started_at,
            copies: Mutex::default(),
            state: Mutex::new(state),
        });
        let exec = Exec::new(system.clone(), root, window, is_order_reversed);

        Harness {
            exec,
            system,
            is_order_reversed,
            last_press: None,
        }
    }

    /// Проверяет, что компоненты, исполнитель и система согласны между собой: у каждой вкладки есть
    /// текст, вопросы относятся к открытым файлам, подписки исполнителя совпадают с подписками
    /// системы, а повторная доставка `changed` ничего не меняет.
    pub fn check(&mut self) {
        self.settle();
        if self.exec.should_close() {
            return;
        }
        let components: Vec<ComponentId> = editor_components().collect();
        assert_eq!(
            self.exec.changed_by_resend(&components),
            [],
            "повтор changed сменил опубликованное"
        );
        self.settle();

        let views = self.exec.views();
        let texts: BTreeSet<&PathBuf> = views.ids::<Text>().collect();
        let tab_path = |id: &PlaceId| match &id.area.area {
            AreaId::Text(path) if id.parent == EDITOR => Some(path.clone()),
            _ => None,
        };
        let tabs: BTreeSet<PathBuf> = views.ids::<Place>().filter_map(tab_path).collect();
        assert!(tabs.iter().eq(texts.iter().copied()), "{tabs:?} {texts:?}");
        for (path, opening_id) in self.exec.tabs() {
            assert_eq!(
                views.read::<Text>(&path).unwrap().opening_id,
                opening_id,
                "{path:?}"
            );
        }
        let is_previewed = |path: &PathBuf| {
            let mut places = views.ids::<Place>();
            let is_on_top = |id: &&PlaceId| views.read::<Place>(id).is_some_and(|it| it.on_top);

            places.any(|id| id.area == text_area(path.clone()) && is_on_top(&id))
        };
        for path in &texts {
            let is_temporary = views.read::<Text>(path).unwrap().temporary;
            assert!(
                !is_temporary || is_previewed(path),
                "временный без предпросмотра {path:?}"
            );
        }
        let shown_files = views.read::<ShownFiles>(&()).unwrap().paths();
        for path in shown_files {
            assert!(texts.contains(path), "показан закрытый {path:?}");
        }
        for (_, path) in views.ids::<FileQuestion>() {
            assert!(texts.contains(path), "вопрос о закрытом {path:?}");
        }
        assert!(
            views.ids::<PendingWrite>().next().is_none(),
            "запись не кончилась"
        );

        let state = self.system.state();
        let system_subscriptions: BTreeSet<SubscriptionId> = state
            .watches
            .keys()
            .chain(state.servers.keys())
            .copied()
            .collect();
        assert!(
            system_subscriptions
                .iter()
                .eq(self.exec.subscriptions().iter()),
            "подписки"
        );
        // За каталогом `.git` репозитория следит `Vcs`, когда узнаёт о нём.
        let git_dir = views.read::<Project>(&()).map(|root| root.join(".git"));
        let mut watched_dirs: Vec<&Path> = state.watches.values().map(|(dir, _)| &**dir).collect();
        watched_dirs.retain(|dir| Some(*dir) != git_dir.as_deref());
        // У подмодулей каталоги git свои.
        let repository = views.read::<Repository>(&());
        let submodules = repository.map(|repository| &repository.submodules[..]);
        let submodule_dirs: Vec<&PathBuf> = (submodules.unwrap_or_default().iter())
            .filter_map(|submodule| submodule.git_dir())
            .collect();
        watched_dirs.retain(|dir| !submodule_dirs.iter().any(|it| it.as_path() == *dir));
        // За каталогом версий следит `Updates`.
        let versions = state.updates.setup.versions.as_deref();
        watched_dirs.retain(|dir| Some(*dir) != versions);
        watched_dirs.sort();
        // Без проекта следить не за чем.
        let root = views.read::<Project>(&()).into_iter();
        let root = root.filter(|root| !root.as_os_str().is_empty());
        let expected_dirs = root.chain(views.read::<ExpandedFolders>(&()).unwrap());
        let expected_dirs = expected_dirs.map(PathBuf::as_path);
        let settings_files = views.read::<SettingsFiles>(&()).unwrap().iter();
        let expected_dirs: BTreeSet<&Path> = expected_dirs
            .chain(settings_files.filter_map(|file| file.parent()))
            .chain(
                (texts.iter())
                    .filter(|path| !is_untitled(path))
                    .filter_map(|path| path.parent()),
            )
            .filter(|dir| Some(*dir) != git_dir.as_deref())
            .collect();
        assert!(
            watched_dirs.iter().eq(expected_dirs.iter()),
            "слежка {watched_dirs:?}, показано {expected_dirs:?}"
        );
        let mut languages: Vec<Language> = state.servers.values().map(Server::language).collect();
        languages.sort();
        let count = languages.len();
        languages.dedup();
        assert_eq!(languages.len(), count, "серверов языка больше одного");
        // Без проекта серверы не запускаются.
        let has_project = views.project().is_some();
        assert!(has_project || languages.is_empty(), "{languages:?}");
        for path in texts {
            let language = views.read::<Text>(path).and_then(|text| text.served_as());
            let Some(language) =
                language.filter(|_| has_project && state.server_lookup_error.is_none())
            else {
                continue;
            };
            let custom_servers = &views.read::<ToolCommands>(&()).unwrap().servers;
            let Some(entry) = registry::entry(language.module(), custom_servers) else {
                continue;
            };
            let language_with_server = Language::TABLE[entry.modules[0]].0;
            // У записи есть только названные в ней серверы.
            let has_server = match &state.recording {
                Some(recording) => recording.servers.contains_key(&entry.modules[0]),
                None => !state.missing_programs.contains(&entry.name),
            };
            if has_server {
                let is_running_or_failed = languages.contains(&language_with_server)
                    != state.failed_servers.contains(&language_with_server);
                assert!(is_running_or_failed, "нет сервера {path:?}");
            }
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.system.dir.join(name)
    }

    /// Исполняет работы очередей и принимает фоновые сообщения, пока они не кончатся. Ответы
    /// сервера ждут `work_on_replies`. Паникует, если за `MAX_WORK_ROUNDS` кругов работа не
    /// кончилась.
    pub fn work(&mut self) {
        self.work_with(|system, work| work.run(system));
    }

    /// То же, но каждую работу исполняет `run`.
    pub fn work_with(&mut self, mut run: impl FnMut(&FakeSystem, RunnableWork) -> FinishedWork) {
        let mut last_works = Vec::new();
        for _ in 0..MAX_WORK_ROUNDS {
            let works = self.exec.take_works();
            let work_names: Vec<_> = works.iter().map(|it| (it.queue(), it.name())).collect();
            let finished_works: Vec<_> = works
                .into_iter()
                .map(|work| run(&self.system, work))
                .collect();
            let is_idle = finished_works.is_empty();
            self.finish(finished_works);
            if !self.exec.receive_background() && is_idle {
                return;
            }
            last_works = work_names;
        }
        panic!("работа не стихает за {MAX_WORK_ROUNDS} кругов, последние: {last_works:?}");
    }

    /// Доставляет ответы, которые держал сервер, и доводит начатое ими до конца. Возвращает,
    /// сколько было ответов.
    pub fn work_on_replies(&mut self) -> usize {
        let count = self.deliver_replies();
        self.work();

        count
    }

    /// Доставляет ответы, которые держал сервер, но работ очередей не исполняет. Возвращает,
    /// сколько было ответов.
    pub fn deliver_replies(&mut self) -> usize {
        let mut replies = std::mem::take(&mut self.system.state().delayed_replies);
        if self.is_order_reversed {
            replies.reverse();
        }
        let count = replies.len();
        replies.into_iter().for_each(|reply| (reply.send)());
        self.receive_all();

        count
    }

    /// Принимает фоновые сообщения, пока они не кончатся.
    pub fn receive_all(&mut self) {
        for _ in 0..MAX_WORK_ROUNDS {
            if !self.exec.receive_background() {
                return;
            }
        }
        panic!("сообщения не стихают за {MAX_WORK_ROUNDS} кругов");
    }

    /// Доводит до конца всё начатое.
    pub fn settle(&mut self) {
        self.work();
        for _ in 0..MAX_WORK_ROUNDS {
            if self.work_on_replies() == 0 {
                return;
            }
        }
        panic!("ответы серверов не стихают за {MAX_WORK_ROUNDS} кругов");
    }

    /// Исполняет работы очередей, но итоги исполнителю не отдаёт.
    pub fn run_works(&mut self) -> Vec<FinishedWork> {
        self.exec
            .take_works()
            .into_iter()
            .map(|work| work.run(&*self.system))
            .collect()
    }

    pub fn finish(&mut self, mut finished_works: Vec<FinishedWork>) {
        if self.is_order_reversed {
            finished_works.reverse();
        }
        for work in finished_works {
            self.exec.work_finished(work);
        }
    }

    /// Компонент запаникует в первом же вызове `method`, перед обращением номер `checkpoint` к
    /// исполнителю; 0 - раньше, чем начнётся его код.
    pub fn panic_at(&mut self, component: ComponentId, method: ComponentCall, checkpoint: usize) {
        panic_injection::inject(Some(InjectedPanic {
            component,
            method,
            call_number: 0,
            checkpoint,
            times: 1,
        }));
    }

    pub fn assert_panicked(&self) {
        assert_eq!(panic_injection::pending(), None, "паника не случилась");
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.assert_panicked();
        }
    }
}
