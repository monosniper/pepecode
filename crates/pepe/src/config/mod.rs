//! Настройки: владелец действующих `Settings` (с раскладкой), значения - в файл настроек
//! вопросом к `Disk`, применение его текста: ответ записи, перечитанная и записанная вкладка.

pub mod msg;
pub mod view;

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use msg::ConfigMsg;
use pepe_lib::{
    config::settings::{self, Settings, code_size},
    infra::dirs::{expand_home, shorten_home},
    keymap::Bindings,
};
use pepe_ui::{
    draw::{FONT_SIZE, Look, Scale},
    keys::Labels,
    text::{Phrase, Text as Words, t},
};
use view::{
    ChangedFolders, CheckSettings, ChecksView, CurrentSettings, InlaySetting, Keymap, Language,
    Languages, LanguagesView, Style, ToolCommands, ToolsView, TuningView, WrapSetting,
};

use crate::{
    disk::{
        Disk,
        msg::{DiskMsg, Settings as Values},
    },
    exec::{
        Component, ComponentId, ComputeView, Cx, Reply, TrackedMap, TrackingReader, ViewId,
        ViewTypeId,
        view::{Project, Window},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    status::msg::StatusMsg,
    texts::{
        msg::{How, TextsMsg},
        view::Text,
    },
};

/// Запись значений в файл настроек.
const STORE: RequestSlot = RequestSlot::new("settings");
/// Чтение файла настроек после сброса.
const REREAD: RequestSlot = RequestSlot::new("reread settings");

struct Modules {
    on: LanguagesView,
}

/// Применённые настройки.
struct Taste {
    settings: Arc<Settings>,
    keymap: Arc<Bindings>,
    /// Подписи сочетаний.
    keys: Labels,
    /// Путь файла настроек для экрана настроек: дом - `~`.
    shown: Arc<str>,
}

impl Taste {
    fn new(settings: Settings, shown: Arc<str>) -> Self {
        Taste {
            keymap: Arc::new(settings.keymap.clone()),
            keys: settings.keymap.labels(),
            settings: Arc::new(settings),
            shown,
        }
    }
}

struct Commands(ToolsView);

impl From<&Settings> for Commands {
    fn from(settings: &Settings) -> Self {
        Commands(ToolsView {
            servers: settings.servers.to_vec().into(),
            claude: settings.claude.clone(),
        })
    }
}

/// Свои проверки кода.
struct Checking(ChecksView);

impl From<&Settings> for Checking {
    fn from(settings: &Settings) -> Self {
        Checking(ChecksView {
            list: settings.checks.to_vec().into(),
            whole: settings.whole_project,
        })
    }
}

impl Taste {
    /// Размер кода на `step` пунктов другой; без шага - как у интерфейса. `None` - упор в предел.
    fn code_size(&self, step: Option<i32>) -> Option<f32> {
        let usual = (self.settings.zoom * FONT_SIZE).round();
        let now = self.settings.code_size();
        let size = step.map_or(usual, |step| code_size(now, step));

        (step.is_none() || size != now.round()).then_some(size)
    }
}

/// Вкладка файла настроек, как её видели последний раз: открытие, ревизия, правлена ли.
#[derive(Clone, Copy, PartialEq)]
struct Tab {
    opened: u64,
    revision: u64,
    dirty: bool,
}

pub struct Config {
    commands: TrackedMap<Commands>,
    checking: TrackedMap<Checking>,
    modules: TrackedMap<Modules>,
    taste: TrackedMap<Taste>,
    /// Файл настроек; `None` - каталога настроек нет.
    file: Option<PathBuf>,
    home: Option<PathBuf>,
    /// Текст файла, применённый последним: тот же текст второй раз не применяется.
    applied: String,
    /// Сколько раз настройки сменились: чтение после сброса, которое обогнала смена, устарело.
    applies: u64,
    /// Вкладка файла настроек.
    tab: Option<Tab>,
}

views_from_state! { Config {
    commands: Commands[id: ()] => { ToolCommands(id) }
    checking: Checking[id: ()] => { CheckSettings(id) }
    modules: Modules[id: ()] => { Languages(id) }
    taste: Taste[id: ()] => {
        Style(id),
        WrapSetting(id),
        Keymap(id),
        ChangedFolders(id),
        InlaySetting(id),
        CurrentSettings(id),
    }
} }

impl ComputeView<ToolCommands> for Commands {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> ToolsView {
        self.0.clone()
    }
}

impl ComputeView<CheckSettings> for Checking {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> ChecksView {
        self.0.clone()
    }
}

impl ComputeView<Languages> for Modules {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> LanguagesView {
        self.on.clone()
    }
}

impl ComputeView<Style> for Taste {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> Arc<Look> {
        let window = seen.read::<Window>(&()).map_or(1.0, |window| window.scale);

        Arc::new(Look {
            theme: self.settings.theme,
            scale: Scale {
                ui: window as f32 * self.settings.zoom,
                code: self.settings.code_zoom(),
            },
            keys: self.keys.clone(),
        })
    }
}

impl ComputeView<WrapSetting> for Taste {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> bool {
        self.settings.wrap
    }
}

impl ComputeView<ChangedFolders> for Taste {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> bool {
        self.settings.changed_folders
    }
}

impl ComputeView<InlaySetting> for Taste {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> bool {
        self.settings.inlays
    }
}

impl ComputeView<Keymap> for Taste {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Arc<Bindings> {
        Arc::clone(&self.keymap)
    }
}

impl ComputeView<CurrentSettings> for Taste {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> TuningView {
        TuningView {
            settings: Arc::clone(&self.settings),
            file: Arc::clone(&self.shown),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        let on = LanguagesView::of_modules([Language::Rust, Language::Python]);

        let settings = Settings::default();

        Config {
            commands: TrackedMap::with_initial([((), Commands::from(&settings))]),
            checking: TrackedMap::with_initial([((), Checking::from(&settings))]),
            modules: TrackedMap::with_initial([((), Modules { on })]),
            taste: TrackedMap::with_initial([((), Taste::new(settings, "".into()))]),
            file: None,
            home: None,
            applied: String::new(),
            applies: 0,
            tab: None,
        }
    }
}

impl Config {
    fn settings(&self) -> Option<&Arc<Settings>> {
        Some(&self.taste.get(&())?.settings)
    }

    /// Действуют настройки `settings`.
    fn replace(&mut self, settings: Settings, cx: &mut Cx<Self>) {
        self.applies += 1;
        if let Some(commands) = self.commands.get_mut(&(), cx) {
            *commands = Commands::from(&settings);
        }
        if let Some(checking) = self.checking.get_mut(&(), cx) {
            *checking = Checking::from(&settings);
        }
        if let Some(modules) = self.modules.get_mut(&(), cx) {
            modules.on = LanguagesView::of_settings(&settings.languages);
        }
        if let Some(taste) = self.taste.get_mut(&(), cx) {
            *taste = Taste::new(settings, Arc::clone(&taste.shown));
        }
    }

    /// Текст файла настроек `text` применяется, если он не тот же, что применён последним.
    fn on_disk(&mut self, text: String, cx: &mut Cx<Self>) {
        if text != self.applied {
            self.apply(text, cx);
        }
    }

    /// Настройки из текста `text`; первая строка о том, что в нём не разобрано, - в строке
    /// статуса, остальные - в журнале.
    fn apply(&mut self, text: String, cx: &mut Cx<Self>) {
        let (settings, problems) = settings::parse(&text);
        self.applied = text;
        self.replace(settings, cx);
        for problem in problems.iter().skip(1) {
            log!("{problem}");
        }
        if let Some(problem) = problems.into_iter().next() {
            cx.send(StatusMsg::Show(problem));
        }
    }

    /// Значения - в файл настроек вопросом к `Disk`.
    fn store(&mut self, values: Vec<(String, Option<String>)>, cx: &mut Cx<Self>) {
        let Some(file) = self.file.clone() else {
            return cx.send(StatusMsg::Fail(t(Words::NoSettingsDir).into()));
        };
        // Записи идут полосой записи по одной и с `keep`: вопрос того же места прежний не снимает,
        // ответы приходят по порядку, текст поздней содержит значения ранних.
        cx.ask::<Disk>(Values { file, values }, STORE, ConfigMsg::Stored);
    }

    /// Ответ записи: новый текст файла применяется, открытая вкладка файла сверяется с диском;
    /// отказ - в строке статуса.
    fn stored(&mut self, said: Reply<Result<String, String>>, cx: &mut Cx<Self>) {
        match said {
            Reply::Answered(Ok(text)) => {
                self.apply(text, cx);
                if let Some(file) = self.file.clone().filter(|_| self.tab.is_some()) {
                    cx.send(DiskMsg::Recheck(file));
                }
            }
            Reply::Answered(Err(error)) => cx.send(StatusMsg::Fail(error)),
            Reply::Withdrawn | Reply::ServiceReset => {}
        }
    }

    fn code_size(&mut self, step: Option<i32>, cx: &mut Cx<Self>) {
        let size = self.taste.get(&()).and_then(|it| it.code_size(step));
        let Some(size) = size else {
            return;
        };
        let Some(mut next) = self.settings().map(|it| Settings::clone(it)) else {
            return;
        };
        next.code_size = Some(size);
        self.replace(next, cx);
        cx.send(StatusMsg::Show(Phrase::CodeSizeIs(&size).to_string()));
        self.store(vec![("code_size".into(), Some(size.to_string()))], cx);
    }

    /// Вкладка файла настроек; файла нет - с образцом, каталога настроек нет - отказ.
    fn open_file(&self, cx: &mut Cx<Self>) {
        let Some(path) = self.file.clone() else {
            return cx.send(StatusMsg::Fail(t(Words::NoSettingsDir).into()));
        };
        let how = How {
            show: true,
            template: Some(settings::TEMPLATE),
            ..How::default()
        };
        cx.send(TextsMsg::Open {
            path,
            at: None,
            how,
        });
    }

    /// Вкладка кода своей проверки по пути `path` из её команды: проверка запускается в
    /// каталоге проекта, относительный путь - от него.
    fn open_check(&self, path: &str, cx: &mut Cx<Self>) {
        let home = self.home.clone().unwrap_or_default();
        let path = PathBuf::from(expand_home(path, &home));
        let path = match cx.read::<Project>(&()) {
            Some(root) => root.join(path),
            None => path,
        };
        let how = How {
            show: true,
            ..How::default()
        };
        cx.send(TextsMsg::Open {
            path,
            at: None,
            how,
        });
    }

    /// Новая своя проверка `check-N` с первым свободным `N`: две её строки - в запись, образец
    /// её кода - во вкладке.
    fn add_check(&mut self, cx: &mut Cx<Self>) {
        let Some(settings) = self.settings() else {
            return;
        };
        let taken = |name: &str| settings.checks.iter().any(|check| check.name == name);
        let name = (1..)
            .map(|number| format!("check-{number}"))
            .find(|name| !taken(name))
            .unwrap_or_default();
        let Some(folder) =
            (self.file.as_deref()).and_then(|file| Some(file.parent()?.join("checks")))
        else {
            return;
        };
        let script = folder.join(format!("{name}.sh"));
        let home = self.home.clone().unwrap_or_default();
        let shown = shorten_home(&script, &home);
        self.store(
            vec![
                (
                    format!("check.{name}"),
                    Some(format!("sh {shown} {{files}}")),
                ),
                (format!("check.{name}.files"), Some("php".into())),
            ],
            cx,
        );
        let how = How {
            show: true,
            template: Some(t(Words::CheckTemplate)),
            ..How::default()
        };
        cx.send(TextsMsg::Open {
            path: script,
            at: None,
            how,
        });
    }

    /// Вкладка файла настроек сменилась: записанная без правок или перечитанная - применить.
    /// Только что открытая - запомнить.
    fn tab(&mut self, path: &Path, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path.to_path_buf()) else {
            self.tab = None;
            return;
        };
        let now = Tab {
            opened: text.opened,
            revision: text.revision(),
            dirty: text.dirty,
        };
        let was = self.tab.replace(now);
        let fresh = was.is_none_or(|was| was.opened != now.opened);
        if !fresh && !now.dirty && was != Some(now) {
            self.on_disk(text.snapshot.text(), cx);
        }
    }

    /// Файл перечитывается после сброса.
    fn reread(&self, cx: &mut Cx<Self>) {
        let Some(file) = self.file.clone() else {
            return;
        };
        let applies = self.applies;
        let read = Query::new(WorkQueue::Reads, move |world| {
            match world.read(&file, None) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Some(String::new()),
                read => read.ok().map(|(buffer, _)| buffer.snapshot().text()),
            }
        });
        cx.query(read.in_slot(REREAD), move |answer| {
            ConfigMsg::Reread(applies, answer)
        });
    }
}

impl Component for Config {
    const ID: ComponentId = ComponentId::Config;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Text];
    type Msg = ConfigMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: ConfigMsg, cx: &mut Cx<Self>) {
        match msg {
            ConfigMsg::Flip(language) => {
                if let Some(modules) = self.modules.get_mut(&(), cx) {
                    modules.on = modules.on.flipped(language);
                }
            }
            ConfigMsg::CodeSize { step } => self.code_size(step, cx),
            ConfigMsg::Settings(settings) => self.replace(*settings, cx),
            ConfigMsg::File { file, home, shown } => {
                (self.file, self.home) = (file, home);
                if let Some(taste) = self.taste.get_mut(&(), cx) {
                    taste.shown = shown.into();
                }
            }
            ConfigMsg::Store(values) => self.store(values, cx),
            ConfigMsg::Stored(said) => self.stored(said, cx),
            ConfigMsg::OpenFile => self.open_file(cx),
            ConfigMsg::OpenCheck(path) => self.open_check(&path, cx),
            ConfigMsg::AddCheck => self.add_check(cx),
            ConfigMsg::Reread(applies, Answer::Fresh(Some(text))) if applies == self.applies => {
                self.on_disk(text, cx);
            }
            ConfigMsg::Reread(..) => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        if let ViewId::Text(path) = key
            && self.file.as_ref() == Some(path)
        {
            let path = path.clone();
            self.tab(&path, cx);
        }
    }

    /// Настройки, файл и вкладка остаются; применённый текст забыт: файл перечитывается и
    /// применяется заново.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Config {
            commands: std::mem::take(&mut self.commands),
            checking: std::mem::take(&mut self.checking),
            modules: std::mem::take(&mut self.modules),
            taste: std::mem::take(&mut self.taste),
            file: self.file.take(),
            home: self.home.take(),
            applies: self.applies,
            tab: self.tab,
            ..Config::default()
        };
        self.reread(cx);
    }
}
