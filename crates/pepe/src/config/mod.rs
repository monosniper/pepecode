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
    draw::{FONT_SIZE, Scale, UiStyle},
    keys::ShortcutLabels,
    text::{Phrase, UiText, t},
};
use view::{
    ChangedFoldersSetting, CheckSettings, CheckSettingsView, CurrentSettings, CurrentSettingsView,
    InlaySetting, Keymap, Language, Languages, LanguagesView, Style, ToolCommands,
    ToolCommandsView, WrapSetting,
};

use crate::{
    disk::{
        Disk,
        msg::{DiskMsg, SettingsWrite},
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
        msg::{OpenParams, TextsMsg},
        view::Text,
    },
};

/// Запись значений в файл настроек.
const STORE: RequestSlot = RequestSlot::new("settings");
/// Чтение файла настроек после сброса.
const REREAD: RequestSlot = RequestSlot::new("reread settings");

struct EnabledLanguages {
    languages: LanguagesView,
}

/// Применённые настройки.
struct AppliedSettings {
    settings: Arc<Settings>,
    keymap: Arc<Bindings>,
    /// Подписи сочетаний.
    key_labels: ShortcutLabels,
    /// Путь файла настроек для экрана настроек: дом - `~`.
    shown: Arc<str>,
}

impl AppliedSettings {
    fn new(settings: Settings, shown: Arc<str>) -> Self {
        AppliedSettings {
            keymap: Arc::new(settings.keymap.clone()),
            key_labels: settings.keymap.labels(),
            settings: Arc::new(settings),
            shown,
        }
    }
}

struct ToolCommandsState(ToolCommandsView);

impl From<&Settings> for ToolCommandsState {
    fn from(settings: &Settings) -> Self {
        ToolCommandsState(ToolCommandsView {
            servers: settings.servers.to_vec().into(),
            claude: settings.claude.clone(),
        })
    }
}

/// Свои проверки кода.
struct CheckSettingsState(CheckSettingsView);

impl From<&Settings> for CheckSettingsState {
    fn from(settings: &Settings) -> Self {
        CheckSettingsState(CheckSettingsView {
            list: settings.checks.to_vec().into(),
            whole_project: settings.whole_project,
        })
    }
}

impl AppliedSettings {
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
struct SettingsFileTab {
    opened: u64,
    revision: u64,
    dirty: bool,
}

pub struct Config {
    commands: TrackedMap<ToolCommandsState>,
    check_settings: TrackedMap<CheckSettingsState>,
    enabled_languages: TrackedMap<EnabledLanguages>,
    applied_settings: TrackedMap<AppliedSettings>,
    /// Файл настроек; `None` - каталога настроек нет.
    file: Option<PathBuf>,
    home: Option<PathBuf>,
    /// Текст файла, применённый последним: тот же текст второй раз не применяется.
    applied_text: String,
    /// Сколько раз настройки сменились: чтение после сброса, которое обогнала смена, устарело.
    apply_count: u64,
    /// Вкладка файла настроек.
    tab: Option<SettingsFileTab>,
}

views_from_state! { Config {
    commands: ToolCommandsState[id: ()] => { ToolCommands(id) }
    check_settings: CheckSettingsState[id: ()] => { CheckSettings(id) }
    enabled_languages: EnabledLanguages[id: ()] => { Languages(id) }
    applied_settings: AppliedSettings[id: ()] => {
        Style(id),
        WrapSetting(id),
        Keymap(id),
        ChangedFoldersSetting(id),
        InlaySetting(id),
        CurrentSettings(id),
    }
} }

impl ComputeView<ToolCommands> for ToolCommandsState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> ToolCommandsView {
        self.0.clone()
    }
}

impl ComputeView<CheckSettings> for CheckSettingsState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> CheckSettingsView {
        self.0.clone()
    }
}

impl ComputeView<Languages> for EnabledLanguages {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> LanguagesView {
        self.languages.clone()
    }
}

impl ComputeView<Style> for AppliedSettings {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Arc<UiStyle> {
        let window = views.read::<Window>(&()).map_or(1.0, |window| window.scale);

        Arc::new(UiStyle {
            theme: self.settings.theme,
            scale: Scale {
                ui: window as f32 * self.settings.zoom,
                code: self.settings.code_zoom(),
            },
            keys: self.key_labels.clone(),
        })
    }
}

impl ComputeView<WrapSetting> for AppliedSettings {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> bool {
        self.settings.wrap
    }
}

impl ComputeView<ChangedFoldersSetting> for AppliedSettings {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> bool {
        self.settings.changed_folders
    }
}

impl ComputeView<InlaySetting> for AppliedSettings {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> bool {
        self.settings.inlays
    }
}

impl ComputeView<Keymap> for AppliedSettings {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Arc<Bindings> {
        Arc::clone(&self.keymap)
    }
}

impl ComputeView<CurrentSettings> for AppliedSettings {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> CurrentSettingsView {
        CurrentSettingsView {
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
            commands: TrackedMap::with_initial([((), ToolCommandsState::from(&settings))]),
            check_settings: TrackedMap::with_initial([((), CheckSettingsState::from(&settings))]),
            enabled_languages: TrackedMap::with_initial([((), EnabledLanguages { languages: on })]),
            applied_settings: TrackedMap::with_initial([(
                (),
                AppliedSettings::new(settings, "".into()),
            )]),
            file: None,
            home: None,
            applied_text: String::new(),
            apply_count: 0,
            tab: None,
        }
    }
}

impl Config {
    fn settings(&self) -> Option<&Arc<Settings>> {
        Some(&self.applied_settings.get(&())?.settings)
    }

    /// Действуют настройки `settings`.
    fn set_settings(&mut self, settings: Settings, cx: &mut Cx<Self>) {
        self.apply_count += 1;
        if let Some(commands) = self.commands.get_mut(&(), cx) {
            *commands = ToolCommandsState::from(&settings);
        }
        if let Some(checking) = self.check_settings.get_mut(&(), cx) {
            *checking = CheckSettingsState::from(&settings);
        }
        if let Some(modules) = self.enabled_languages.get_mut(&(), cx) {
            modules.languages = LanguagesView::of_settings(&settings.languages);
        }
        if let Some(taste) = self.applied_settings.get_mut(&(), cx) {
            *taste = AppliedSettings::new(settings, Arc::clone(&taste.shown));
        }
    }

    /// Текст файла настроек `text` применяется, если он не тот же, что применён последним.
    fn apply_if_changed(&mut self, text: String, cx: &mut Cx<Self>) {
        if text != self.applied_text {
            self.apply(text, cx);
        }
    }

    /// Настройки из текста `text`; первая строка о том, что в нём не разобрано, - в строке
    /// статуса, остальные - в журнале.
    fn apply(&mut self, text: String, cx: &mut Cx<Self>) {
        let (settings, problems) = settings::parse(&text);
        self.applied_text = text;
        self.set_settings(settings, cx);
        for problem in problems.iter().skip(1) {
            log!("{problem}");
        }
        if let Some(problem) = problems.into_iter().next() {
            cx.send(StatusMsg::Show(problem));
        }
    }

    /// Значения - в файл настроек вопросом к `Disk`.
    fn save_values(&mut self, values: Vec<(String, Option<String>)>, cx: &mut Cx<Self>) {
        let Some(file) = self.file.clone() else {
            return cx.send(StatusMsg::Fail(t(UiText::NoSettingsDir).into()));
        };
        // Записи идут очередью работ записи по одной и с `must_finish`: новый запрос того же места прежний
        // не отменяет, ответы приходят по порядку, текст поздней содержит значения ранних.
        cx.ask::<Disk>(SettingsWrite { file, values }, STORE, ConfigMsg::Stored);
    }

    /// Ответ записи: новый текст файла применяется, открытая вкладка файла проверяется на диске;
    /// отказ - в строке статуса.
    fn finish_save(&mut self, said: Reply<Result<String, String>>, cx: &mut Cx<Self>) {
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
        let size = self
            .applied_settings
            .get(&())
            .and_then(|it| it.code_size(step));
        let Some(size) = size else {
            return;
        };
        let Some(mut next) = self.settings().map(|it| Settings::clone(it)) else {
            return;
        };
        next.code_size = Some(size);
        self.set_settings(next, cx);
        cx.send(StatusMsg::Show(Phrase::CodeSizeIs(&size).to_string()));
        self.save_values(vec![("code_size".into(), Some(size.to_string()))], cx);
    }

    /// Вкладка файла настроек; файла нет - с образцом, каталога настроек нет - отказ.
    fn open_file(&self, cx: &mut Cx<Self>) {
        let Some(path) = self.file.clone() else {
            return cx.send(StatusMsg::Fail(t(UiText::NoSettingsDir).into()));
        };
        let how = OpenParams {
            show: true,
            template: Some(settings::TEMPLATE),
            ..OpenParams::default()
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
        let how = OpenParams {
            show: true,
            ..OpenParams::default()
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
        self.save_values(
            vec![
                (
                    format!("check.{name}"),
                    Some(format!("sh {shown} {{files}}")),
                ),
                (format!("check.{name}.files"), Some("php".into())),
            ],
            cx,
        );
        let how = OpenParams {
            show: true,
            template: Some(t(UiText::CheckTemplate)),
            ..OpenParams::default()
        };
        cx.send(TextsMsg::Open {
            path: script,
            at: None,
            how,
        });
    }

    /// Вкладка файла настроек сменилась: записанная без правок или перечитанная - применить.
    /// Только что открытая - запомнить.
    fn sync_settings_tab(&mut self, path: &Path, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path.to_path_buf()) else {
            self.tab = None;
            return;
        };
        let now = SettingsFileTab {
            opened: text.opened,
            revision: text.revision(),
            dirty: text.dirty,
        };
        let was = self.tab.replace(now);
        let fresh = was.is_none_or(|was| was.opened != now.opened);
        if !fresh && !now.dirty && was != Some(now) {
            self.apply_if_changed(text.snapshot.text(), cx);
        }
    }

    /// Файл перечитывается после сброса.
    fn reread(&self, cx: &mut Cx<Self>) {
        let Some(file) = self.file.clone() else {
            return;
        };
        let applies = self.apply_count;
        let read = Query::new(WorkQueue::Reads, move |system| {
            match system.read(&file, None) {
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
            ConfigMsg::ToggleLanguage(language) => {
                if let Some(modules) = self.enabled_languages.get_mut(&(), cx) {
                    modules.languages = modules.languages.with_toggled(language);
                }
            }
            ConfigMsg::CodeSize { step } => self.code_size(step, cx),
            ConfigMsg::Settings(settings) => self.set_settings(*settings, cx),
            ConfigMsg::SettingsPath { file, home, shown } => {
                (self.file, self.home) = (file, home);
                if let Some(taste) = self.applied_settings.get_mut(&(), cx) {
                    taste.shown = shown.into();
                }
            }
            ConfigMsg::Store(values) => self.save_values(values, cx),
            ConfigMsg::Stored(said) => self.finish_save(said, cx),
            ConfigMsg::OpenFile => self.open_file(cx),
            ConfigMsg::OpenCheck(path) => self.open_check(&path, cx),
            ConfigMsg::AddCheck => self.add_check(cx),
            ConfigMsg::Reread(applies, Answer::Fresh(Some(text)))
                if applies == self.apply_count =>
            {
                self.apply_if_changed(text, cx);
            }
            ConfigMsg::Reread(..) => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        if let ViewId::Text(path) = key
            && self.file.as_ref() == Some(path)
        {
            let path = path.clone();
            self.sync_settings_tab(&path, cx);
        }
    }

    /// Настройки, файл и вкладка остаются; применённый текст забыт: файл перечитывается и
    /// применяется заново.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Config {
            commands: std::mem::take(&mut self.commands),
            check_settings: std::mem::take(&mut self.check_settings),
            enabled_languages: std::mem::take(&mut self.enabled_languages),
            applied_settings: std::mem::take(&mut self.applied_settings),
            file: self.file.take(),
            home: self.home.take(),
            apply_count: self.apply_count,
            tab: self.tab,
            ..Config::default()
        };
        self.reread(cx);
    }
}
