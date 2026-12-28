//! Настройки. Хранит действующие `Settings` вместе с раскладкой клавиш, пишет значения в файл через
//! `Disk` и применяет его новый текст: после записи, после сохранения и перечитывания вкладки.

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
    infra::{
        dirs::{expand_home, shorten_home},
        panics::internal_error,
    },
    keymap::Bindings,
    platform::shell,
};
use pepe_ui::{
    draw::{CodeFontChoice, FONT_SIZE, Scale, UiStyle},
    keys::ShortcutLabels,
    text::{LanguageChoice, Phrase, UiText, t},
};
use view::{
    ChangedFoldersSetting, CheckSettings, CheckSettingsView, CodeFontSetting, CurrentSettings,
    CurrentSettingsView, FormatSettings, FormatSettingsView, IndentationSetting,
    IndentationSettingView, InlaySetting, InvisiblesSetting, Keymap, Language, Languages,
    LanguagesView, Style, ToolCommands, ToolCommandsView, UiLanguageSetting, WrapSetting,
};

use crate::{
    disk::{
        Disk,
        msg::{DiskMsg, DiskReply, DiskRequest, SettingsWrite},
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

const STORE: RequestSlot = RequestSlot::new("settings");
const REREAD: RequestSlot = RequestSlot::new("reread settings");

struct EnabledLanguages {
    languages: LanguagesView,
}

struct AppliedSettings {
    settings: Arc<Settings>,
    keymap: Arc<Bindings>,
    key_labels: ShortcutLabels,
    /// Путь файла настроек для экрана настроек; домашний каталог показан как `~`.
    display_path: Arc<str>,
}

impl AppliedSettings {
    fn new(settings: Settings, display_path: Arc<str>) -> Self {
        AppliedSettings {
            keymap: Arc::new(settings.keymap.clone()),
            key_labels: settings.keymap.labels(),
            settings: Arc::new(settings),
            display_path,
        }
    }
}

struct ToolCommandsState(ToolCommandsView);

impl From<&Settings> for ToolCommandsState {
    fn from(settings: &Settings) -> Self {
        ToolCommandsState(ToolCommandsView {
            servers: settings.servers.to_vec().into(),
            claude: settings.claude.clone(),
            git_lfs: settings.git_lfs.clone(),
        })
    }
}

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
    /// Новый размер кода: нынешний, изменённый на `step` пунктов, а без шага - как у интерфейса.
    /// `None` - размер уже предельный и не изменился.
    fn code_size(&self, step: Option<i32>) -> Option<f32> {
        let default_size = (self.settings.zoom * FONT_SIZE).round();
        let current_size = self.settings.code_size();
        let size = step.map_or(default_size, |step| code_size(current_size, step));

        (step.is_none() || size != current_size.round()).then_some(size)
    }
}

/// Вкладка файла настроек, какой её видели последний раз: номер открытия, ревизия и есть ли
/// несохранённые правки.
#[derive(Clone, Copy, PartialEq)]
struct SettingsFileTab {
    opening_id: u64,
    revision: u64,
    is_dirty: bool,
}

pub struct Config {
    commands: TrackedMap<ToolCommandsState>,
    check_settings: TrackedMap<CheckSettingsState>,
    enabled_languages: TrackedMap<EnabledLanguages>,
    applied_settings: TrackedMap<AppliedSettings>,
    /// Файл настроек; `None` - каталога настроек нет.
    file: Option<PathBuf>,
    home: Option<PathBuf>,
    /// Текст файла, применённый последним: повторно он не применяется.
    applied_text: String,
    /// Сколько раз настройки сменились. По нему видно, что чтение после сброса устарело, пока шло.
    apply_count: u64,
    /// Сколько записей файла ещё идёт и его текст после последней удачной: он применяется, когда
    /// кончатся все.
    pending_saves: usize,
    saved_text: Option<String>,
    tab: Option<SettingsFileTab>,
}

views_from_state! { Config {
    commands: ToolCommandsState[id: ()] => { ToolCommands(id) }
    check_settings: CheckSettingsState[id: ()] => { CheckSettings(id) }
    enabled_languages: EnabledLanguages[id: ()] => { Languages(id) }
    applied_settings: AppliedSettings[id: ()] => {
        Style(id),
        UiLanguageSetting(id),
        CodeFontSetting(id),
        WrapSetting(id),
        IndentationSetting(id),
        FormatSettings(id),
        Keymap(id),
        ChangedFoldersSetting(id),
        InlaySetting(id),
        InvisiblesSetting(id),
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
        let window_scale = views.read::<Window>(&()).map_or(1.0, |window| window.scale);
        let fonts = views.fonts();

        Arc::new(UiStyle {
            theme: self.settings.theme,
            scale: Scale {
                ui: window_scale as f32 * self.settings.zoom,
                code: self.settings.code_zoom(),
                code_line: fonts.code_line(),
            },
            keys: self.key_labels.clone(),
            fonts_version: fonts.version(),
        })
    }
}

impl ComputeView<UiLanguageSetting> for AppliedSettings {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> LanguageChoice {
        self.settings.ui_language
    }
}

impl ComputeView<CodeFontSetting> for AppliedSettings {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> CodeFontChoice {
        CodeFontChoice {
            family: self.settings.code_font.clone(),
            has_ligatures: self.settings.ligatures,
        }
    }
}

impl ComputeView<WrapSetting> for AppliedSettings {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> bool {
        self.settings.wrap
    }
}

impl ComputeView<IndentationSetting> for AppliedSettings {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> IndentationSettingView {
        IndentationSettingView {
            common: self.settings.indentation,
            by_module: self.settings.language_indentation.into(),
        }
    }
}

impl ComputeView<FormatSettings> for AppliedSettings {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> FormatSettingsView {
        FormatSettingsView {
            by_module: self.settings.formats.to_vec().into(),
            servers: self.settings.servers.to_vec().into(),
        }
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

impl ComputeView<InvisiblesSetting> for AppliedSettings {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> bool {
        self.settings.invisibles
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
            file: Arc::clone(&self.display_path),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        let enabled = LanguagesView::of_modules([Language::Rust, Language::Python]);

        let settings = Settings::default();

        Config {
            commands: TrackedMap::with_initial([((), ToolCommandsState::from(&settings))]),
            check_settings: TrackedMap::with_initial([((), CheckSettingsState::from(&settings))]),
            enabled_languages: TrackedMap::with_initial([(
                (),
                EnabledLanguages { languages: enabled },
            )]),
            applied_settings: TrackedMap::with_initial([(
                (),
                AppliedSettings::new(settings, "".into()),
            )]),
            file: None,
            home: None,
            applied_text: String::new(),
            apply_count: 0,
            pending_saves: 0,
            saved_text: None,
            tab: None,
        }
    }
}

impl Config {
    fn settings(&self) -> Option<&Arc<Settings>> {
        Some(&self.applied_settings.get(&())?.settings)
    }

    /// Делает настройки `settings` действующими.
    fn set_settings(&mut self, settings: Settings, cx: &mut Cx<Self>) {
        self.apply_count += 1;
        if let Some(commands) = self.commands.get_mut(&(), cx) {
            *commands = ToolCommandsState::from(&settings);
        }
        if let Some(check_settings) = self.check_settings.get_mut(&(), cx) {
            *check_settings = CheckSettingsState::from(&settings);
        }
        if let Some(enabled_languages) = self.enabled_languages.get_mut(&(), cx) {
            enabled_languages.languages = LanguagesView::of_settings(&settings);
        }
        if let Some(applied_settings) = self.applied_settings.get_mut(&(), cx) {
            *applied_settings =
                AppliedSettings::new(settings, Arc::clone(&applied_settings.display_path));
        }
    }

    /// Применяет текст файла настроек, если он отличается от применённого последним.
    fn apply_if_changed(&mut self, text: String, cx: &mut Cx<Self>) {
        if text != self.applied_text {
            self.apply(text, cx);
        }
    }

    /// Применяет настройки из текста `text`. Первая ошибка разбора показывается в строке статуса,
    /// остальные и незнакомые ключи идут в журнал. Если сменился язык интерфейса, текст
    /// разбирается ещё раз, уже на новом: ошибки говорят на нём.
    fn apply(&mut self, text: String, cx: &mut Cx<Self>) {
        let (settings, problems) = settings::parse(&text);
        self.applied_text = text;
        let unknown_keys = settings.unknown_keys.clone();
        let is_language_changed =
            (self.settings()).is_some_and(|current| current.ui_language != settings.ui_language);
        self.set_settings(settings, cx);
        if is_language_changed {
            return cx.send(ConfigMsg::LanguageChanged);
        }
        for problem in problems.iter().skip(1).chain(&unknown_keys) {
            log!("{problem}");
        }
        if let Some(problem) = problems.into_iter().next() {
            cx.send(StatusMsg::Show(problem));
        }
    }

    /// Просит `Disk` записать значения в файл настроек.
    fn save_values(&mut self, values: Vec<(String, Option<String>)>, cx: &mut Cx<Self>) {
        let Some(file) = self.file.clone() else {
            return cx.send(StatusMsg::Fail(t(UiText::NoSettingsDir).into()));
        };
        // Записи идут по одной и всегда доводятся до конца: новый запрос на том же месте прежний не
        // отменяет. Ответы приходят по порядку, и текст более поздней записи содержит значения
        // более ранних.
        let request = DiskRequest::Settings(SettingsWrite { file, values });
        cx.ask::<Disk>(request, STORE, ConfigMsg::Stored);
        self.pending_saves += 1;
    }

    /// Запись кончилась. Отказ показывает в строке статуса, а новый текст файла применяет, когда
    /// кончились все записи: в промежуточном нет значений следующих. Если файл открыт во вкладке,
    /// просит `Disk` проверить его.
    fn finish_save(&mut self, reply: Reply<DiskReply>, cx: &mut Cx<Self>) {
        self.pending_saves = self.pending_saves.saturating_sub(1);
        match reply {
            Reply::Answered(DiskReply::Settings(Ok(text))) => self.saved_text = Some(text),
            Reply::Answered(DiskReply::Settings(Err(error))) => cx.send(StatusMsg::Fail(error)),
            Reply::Answered(DiskReply::ClosedFile(_)) | Reply::Withdrawn | Reply::ServiceReset => {}
        }
        if self.pending_saves > 0 {
            return;
        }
        if let Some(text) = self.saved_text.take() {
            self.apply(text, cx);
            if let Some(file) = self.file.clone().filter(|_| self.tab.is_some()) {
                cx.send(DiskMsg::Recheck(file));
            }
        }
    }

    fn code_size(&mut self, step: Option<i32>, cx: &mut Cx<Self>) {
        let size = self
            .applied_settings
            .get(&())
            .and_then(|applied| applied.code_size(step));
        let Some(size) = size else {
            return;
        };
        let Some(mut settings) = self.settings().map(|settings| Settings::clone(settings)) else {
            return;
        };
        settings.code_size = Some(size);
        self.set_settings(settings, cx);
        cx.send(StatusMsg::Show(Phrase::CodeSizeIs(&size).to_string()));
        self.save_values(vec![("code_size".into(), Some(size.to_string()))], cx);
    }

    /// Открывает вкладку файла настроек; если файла нет - с образцом, а если нет каталога настроек,
    /// показывает отказ.
    fn open_file(&self, cx: &mut Cx<Self>) {
        let Some(path) = self.file.clone() else {
            return cx.send(StatusMsg::Fail(t(UiText::NoSettingsDir).into()));
        };
        let params = OpenParams {
            show: true,
            template: Some(settings::template()),
            ..OpenParams::default()
        };
        cx.send(TextsMsg::Open {
            path,
            at: None,
            params,
        });
    }

    /// Открывает код своей проверки по пути из её команды. Проверка запускается в каталоге проекта,
    /// поэтому относительный путь считается от него.
    fn open_check(&self, path: &str, cx: &mut Cx<Self>) {
        let home = self.home.clone().unwrap_or_default();
        let path = PathBuf::from(expand_home(path, &home));
        let path = match cx.read::<Project>(&()) {
            Some(root) => root.join(path),
            None => path,
        };
        let params = OpenParams {
            show: true,
            ..OpenParams::default()
        };
        cx.send(TextsMsg::Open {
            path,
            at: None,
            params,
        });
    }

    /// Добавляет проверку `check-N` с первым свободным `N`: записывает в настройки две её строки и
    /// открывает вкладку с образцом её кода.
    fn add_check(&mut self, cx: &mut Cx<Self>) {
        let Some(settings) = self.settings() else {
            return;
        };
        let is_name_taken = |name: &str| settings.checks.iter().any(|check| check.name == name);
        let name = (1..)
            .map(|number| format!("check-{number}"))
            .find(|name| !is_name_taken(name))
            .unwrap_or_default();
        let Some(folder) =
            (self.file.as_deref()).and_then(|file| Some(file.parent()?.join("checks")))
        else {
            return cx.send(StatusMsg::Fail(t(UiText::NoSettingsDir).into()));
        };
        let Some(sample) = shell::CHECK_SAMPLE else {
            return cx.send(StatusMsg::Fail(t(UiText::Unsupported).into()));
        };
        let script = folder.join(format!("{name}.{}", sample.extension));
        let home = self.home.clone().unwrap_or_default();
        let display_path = shorten_home(&script, &home);
        self.save_values(
            vec![
                (
                    format!("check.{name}"),
                    Some(format!("{} {display_path} {{files}}", sample.program)),
                ),
                (format!("check.{name}.files"), Some("php".into())),
            ],
            cx,
        );
        let params = OpenParams {
            show: true,
            template: Some(t(sample.text)),
            ..OpenParams::default()
        };
        cx.send(TextsMsg::Open {
            path: script,
            at: None,
            params,
        });
    }

    /// Вкладка файла настроек сменилась. Если её сохранили или перечитали, применяет текст, а если
    /// только что открыли - лишь запоминает.
    fn sync_settings_tab(&mut self, path: &Path, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path.to_path_buf()) else {
            self.tab = None;
            return;
        };
        let tab = SettingsFileTab {
            opening_id: text.opening_id,
            revision: text.revision(),
            is_dirty: text.is_dirty,
        };
        let previous_tab = self.tab.replace(tab);
        let is_just_opened =
            previous_tab.is_none_or(|previous_tab| previous_tab.opening_id != tab.opening_id);
        if !is_just_opened && !tab.is_dirty && previous_tab != Some(tab) {
            self.apply_if_changed(text.snapshot.text(), cx);
        }
    }

    /// Перечитывает файл настроек после сброса.
    fn reread(&self, cx: &mut Cx<Self>) {
        let Some(file) = self.file.clone() else {
            return;
        };
        let apply_count = self.apply_count;
        let query = Query::new(WorkQueue::Reads, move |system| {
            match system.read(&file, None) {
                Ok((buffer, _)) => Ok(buffer.snapshot().text()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
                Err(error) => {
                    let (path, error) = (&file.display(), &error);

                    Err(Phrase::NotRead { path, error }.to_string())
                }
            }
        });
        cx.query(query.in_slot(REREAD), move |answer| {
            ConfigMsg::Reread(apply_count, answer)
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
                if let Some(enabled_languages) = self.enabled_languages.get_mut(&(), cx) {
                    enabled_languages.languages =
                        enabled_languages.languages.with_toggled(language);
                }
            }
            ConfigMsg::CodeSize { step } => self.code_size(step, cx),
            ConfigMsg::Settings(settings) => self.set_settings(*settings, cx),
            ConfigMsg::SettingsPath {
                file,
                home,
                display_path,
            } => {
                (self.file, self.home) = (file, home);
                if let Some(applied_settings) = self.applied_settings.get_mut(&(), cx) {
                    applied_settings.display_path = display_path.into();
                }
            }
            ConfigMsg::Store(values) => self.save_values(values, cx),
            ConfigMsg::Stored(reply) => self.finish_save(reply, cx),
            ConfigMsg::OpenFile => self.open_file(cx),
            ConfigMsg::OpenCheck(path) => self.open_check(&path, cx),
            ConfigMsg::AddCheck => self.add_check(cx),
            // Настройки с тех пор применили: прочитанное устарело.
            ConfigMsg::Reread(apply_count, _) if apply_count != self.apply_count => {}
            ConfigMsg::Reread(_, Answer::Fresh(Ok(text)) | Answer::Cached(Ok(text))) => {
                self.apply_if_changed(text, cx);
            }
            ConfigMsg::Reread(_, Answer::Fresh(Err(error)) | Answer::Cached(Err(error))) => {
                cx.send(StatusMsg::Fail(error));
            }
            ConfigMsg::Reread(_, Answer::Failed) => {
                cx.send(StatusMsg::Fail(internal_error().into()));
            }
            ConfigMsg::LanguageChanged => {
                let text = std::mem::take(&mut self.applied_text);
                self.apply(text, cx);
            }
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        if let ViewId::Text(path) = view_id
            && self.file.as_ref() == Some(path)
        {
            let path = path.clone();
            self.sync_settings_tab(&path, cx);
        }
    }

    /// Настройки, файл и вкладка остаются. Применённый текст забывается, поэтому файл
    /// перечитывается и применяется заново.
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
