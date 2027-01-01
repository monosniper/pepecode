//! Настройки. Хранит действующие `Settings` вместе с раскладкой клавиш, пишет значения в файл через
//! `Disk` и применяет его новый текст: после записи, после сохранения и перечитывания вкладки.

pub mod msg;
pub mod view;

use pepe_core::visible_path;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use msg::ConfigMsg;
use pepe_lib::{
    config::settings::{
        self, FILE_NAME, PROJECT_DIRECTORY, ProjectSettings, RulesChange, Settings, SettingsScope,
        SettingsWrite, code_size,
    },
    files::disk::save::is_not_found,
    infra::dirs::{expand_home, shorten_home},
    infra::failure::Failure,
    keymap::Bindings,
    lang::{
        file_languages::{AssignedLanguage, FileLanguages, FileRule, RuleEdit},
        syntax::Language as SyntaxLanguage,
    },
    platform::shell,
};
use pepe_ui::{
    draw::{CodeFontChoice, FONT_SIZE, Scale, UiStyle, parts::Tone},
    keys::ShortcutLabels,
    text::{LanguageChoice, Phrase, UiText, Wording, shown, t},
};
use view::{
    ChangedFoldersSetting, CheckSettings, CheckSettingsView, CodeFontSetting, CurrentSettings,
    CurrentSettingsView, FormatSettings, FormatSettingsView, IndentationSetting,
    IndentationSettingView, InlaySetting, InvisiblesSetting, Keymap, Language, Languages,
    LanguagesView, ProjectSettingsView, SettingsFiles, Style, ToolCommands, ToolCommandsView,
    UiLanguageSetting, WrapSetting,
};

use crate::{
    disk::{
        Disk,
        msg::{DiskEvent, DiskMsg, DiskReply, DiskRequest},
    },
    exec::{
        Component, ComponentId, ComputeView, Cx, Event, Reply, TrackedMap, TrackingReader, ViewId,
        ViewTypeId,
        view::{Project, Window},
        views_from_state,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    settings_screen::msg::SettingsScreenMsg,
    status::msg::{Notice, NoticeAction, Offers, Origin, StatusEvent, StatusMsg},
    texts::{
        msg::{OpenParams, TextsMsg},
        view::Text,
    },
    vcs::view::is_in_request,
};

/// Запросы файла настроек `scope`: запись и чтение.
fn slots(scope: SettingsScope) -> (RequestSlot, RequestSlot) {
    match scope {
        SettingsScope::User => (
            RequestSlot::new("settings"),
            RequestSlot::new("reread settings"),
        ),
        SettingsScope::Project => (
            RequestSlot::new("project settings"),
            RequestSlot::new("reread project settings"),
        ),
    }
}

struct EnabledLanguages {
    languages: LanguagesView,
}

struct AppliedSettings {
    settings: Arc<Settings>,
    keymap: Arc<Bindings>,
    key_labels: ShortcutLabels,
    /// Путь файла настроек для экрана настроек; домашний каталог показан как `~`.
    display_path: Arc<str>,
    project: Option<ProjectSettingsView>,
    files: FileLanguages,
}

impl AppliedSettings {
    /// Настройки `settings` вместо прежних; остальное берётся у `previous`.
    fn new(settings: Settings, previous: Option<&AppliedSettings>) -> Self {
        AppliedSettings {
            keymap: Arc::new(settings.keymap.clone()),
            key_labels: settings.keymap.labels(),
            settings: Arc::new(settings),
            display_path: previous.map_or("".into(), |it| Arc::clone(&it.display_path)),
            project: previous.and_then(|it| it.project.clone()),
            files: previous.map_or_else(FileLanguages::default, |it| it.files.clone()),
        }
    }
}

struct ToolCommandsState(ToolCommandsView);

impl From<&Settings> for ToolCommandsState {
    fn from(settings: &Settings) -> Self {
        ToolCommandsState(ToolCommandsView {
            servers: settings.servers.to_vec().into(),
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

/// Файлы настроек пользователя и проекта для слежки.
#[derive(Default, PartialEq)]
struct SettingsPaths(Vec<PathBuf>);

/// Один из файлов настроек и что с ним сейчас делается.
#[derive(Default)]
struct SettingsFile {
    /// `None` - файлу негде быть: нет каталога настроек или проекта.
    path: Option<PathBuf>,
    /// Текст файла, применённый последним: повторно он не применяется.
    applied_text: Option<String>,
    /// Сколько раз настройки сменились. По нему видно, что чтение устарело, пока шло.
    apply_count: u64,
    /// Сколько записей файла ещё идёт и его текст после последней удачной: он применяется, когда
    /// кончатся все.
    pending_saves: usize,
    saved_text: Option<String>,
    /// Правила действуют, но ещё не записаны.
    has_unsaved_rules: bool,
}

impl SettingsFile {
    fn at(path: Option<PathBuf>) -> Self {
        SettingsFile {
            path,
            ..SettingsFile::default()
        }
    }
}

/// Язык, выбранный для одного открытого файла: он переезжает вместе с файлом.
struct ChosenLanguage {
    path: PathBuf,
    language: AssignedLanguage,
}

/// Вкладка файла настроек, какой её видели последний раз: номер открытия, ревизия и есть ли
/// несохранённые правки.
#[derive(Clone, Copy, PartialEq)]
struct SettingsFileTab {
    opening_id: u64,
    revision: u64,
    is_dirty: bool,
}

/// Правило, которое добавили для показанного файла.
struct AddedRule {
    scope: SettingsScope,
    rule: FileRule,
    /// Шаблон правила, под которое файл подходит раньше: действует оно, а не новое.
    earlier_pattern: Option<String>,
    /// Язык, выбранный для самого файла: он уступил правилу и вернётся, если правило не запишется.
    replaced_choices: BTreeMap<u64, ChosenLanguage>,
}

impl AddedRule {
    /// Сообщение о записанном правиле; его действие открывает правила.
    fn notice(&self, origin: Origin) -> Notice {
        let tone = match self.earlier_pattern {
            Some(_) => Tone::Warning,
            None => Tone::Done,
        };
        let rule = Phrase::AddedRule {
            pattern: shown(&self.rule.pattern),
            language: self
                .rule
                .language()
                .map_or("", SyntaxLanguage::title)
                .into(),
            earlier: self.earlier_pattern.as_deref().map(Into::into),
        };
        let text = Wording::from(UiText::RuleAdded).because(rule);

        Notice {
            actions: vec![NoticeAction::new(UiText::OpenRules)],
            ..Notice::new(origin, tone, text)
        }
    }
}

pub struct Config {
    commands: TrackedMap<ToolCommandsState>,
    check_settings: TrackedMap<CheckSettingsState>,
    enabled_languages: TrackedMap<EnabledLanguages>,
    applied_settings: TrackedMap<AppliedSettings>,
    settings_paths: TrackedMap<SettingsPaths>,
    user_file: SettingsFile,
    project_file: SettingsFile,
    home: Option<PathBuf>,
    /// Вкладка файла настроек пользователя.
    tab: Option<SettingsFileTab>,
    project_settings: ProjectSettings,
    /// По номеру открытия текста.
    chosen_languages: BTreeMap<u64, ChosenLanguage>,
    /// Правила, о записи которых надо сообщить.
    added_rules: Vec<AddedRule>,
    /// Чьи правила открывает уведомление о добавленном.
    offers: Offers<SettingsScope>,
}

views_from_state! { Config {
    commands: ToolCommandsState[id: ()] => { ToolCommands(id) }
    check_settings: CheckSettingsState[id: ()] => { CheckSettings(id) }
    enabled_languages: EnabledLanguages[id: ()] => { Languages(id) }
    settings_paths: SettingsPaths[id: ()] => { SettingsFiles(id) }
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

impl ComputeView<SettingsFiles> for SettingsPaths {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> Vec<PathBuf> {
        self.0.clone()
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
            files: self.files.clone(),
        }
    }
}

impl ComputeView<FormatSettings> for AppliedSettings {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> FormatSettingsView {
        FormatSettingsView {
            by_module: self.settings.formats.to_vec().into(),
            servers: self.settings.servers.to_vec().into(),
            files: self.files.clone(),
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
            project: self.project.clone(),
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
                AppliedSettings::new(settings, None),
            )]),
            settings_paths: TrackedMap::with_initial([((), SettingsPaths::default())]),
            user_file: SettingsFile::default(),
            project_file: SettingsFile::default(),
            home: None,
            tab: None,
            project_settings: ProjectSettings::default(),
            chosen_languages: BTreeMap::new(),
            added_rules: Vec::new(),
            offers: Offers::default(),
        }
    }
}

impl Config {
    fn settings(&self) -> Option<&Arc<Settings>> {
        Some(&self.applied_settings.get(&())?.settings)
    }

    fn file_mut(&mut self, scope: SettingsScope) -> &mut SettingsFile {
        match scope {
            SettingsScope::User => &mut self.user_file,
            SettingsScope::Project => &mut self.project_file,
        }
    }

    fn file(&self, scope: SettingsScope) -> &SettingsFile {
        match scope {
            SettingsScope::User => &self.user_file,
            SettingsScope::Project => &self.project_file,
        }
    }

    /// Сообщает, где лежат файлы настроек.
    fn publish_paths(&mut self, cx: &mut Cx<Self>) {
        let files = [&self.user_file, &self.project_file].into_iter();
        let paths = SettingsPaths(files.filter_map(|file| file.path.clone()).collect());
        if self.settings_paths.get(&()) != Some(&paths)
            && let Some(settings_paths) = self.settings_paths.get_mut(&(), cx)
        {
            *settings_paths = paths;
        }
    }

    /// Правила, которые проверяются до правил пользователя и вместе с ними.
    fn languages_by_rules(&self, scope: SettingsScope, cx: &Cx<Self>) -> FileLanguages {
        let user_rules = (self.settings())
            .filter(|_| scope == SettingsScope::User)
            .map_or(&[][..], |settings| &settings.file_rules);
        let rules = self.project_settings.file_rules.iter().chain(user_rules);

        FileLanguages::new(cx.views().project().cloned(), rules, BTreeMap::new())
    }

    /// Собирает языки файлов из правил и выбранного для отдельных файлов: правила проекта - раньше
    /// общих.
    fn update_file_languages(&mut self, cx: &mut Cx<Self>) {
        let user_rules = self.settings().map(|settings| settings.file_rules.clone());
        let rules = self.project_settings.file_rules.iter();
        let files = FileLanguages::new(
            cx.views().project().cloned(),
            rules.chain(user_rules.iter().flatten()),
            (self.chosen_languages.values())
                .map(|chosen| (chosen.path.clone(), chosen.language))
                .collect(),
        );
        let is_same = |languages: &EnabledLanguages| languages.languages.files == files;
        if self.enabled_languages.get(&()).is_some_and(is_same) {
            return;
        }
        if let Some(enabled_languages) = self.enabled_languages.get_mut(&(), cx) {
            enabled_languages.languages.files = files.clone();
        }
        if let Some(applied_settings) = self.applied_settings.get_mut(&(), cx) {
            applied_settings.files = files;
        }
    }

    /// Делает настройки проекта действующими.
    fn set_project_settings(&mut self, settings: ProjectSettings, cx: &mut Cx<Self>) {
        self.project_file.apply_count += 1;
        self.project_settings = settings;
        let project = cx.views().project().map(|root| {
            let root = root.file_name().map(|name| visible_path(name).into_text());
            let root = root.unwrap_or_default();

            ProjectSettingsView {
                settings: Arc::new(self.project_settings.clone()),
                file: format!("{root}/{PROJECT_DIRECTORY}/{FILE_NAME}").into(),
            }
        });
        if let Some(applied_settings) = self.applied_settings.get_mut(&(), cx) {
            applied_settings.project = project;
        }
        self.update_file_languages(cx);
    }

    /// Открыт другой проект: его настройки читаются из него, а прежние больше не действуют.
    fn project_changed(&mut self, cx: &mut Cx<Self>) {
        let path = (cx.views().project()).map(|root| settings::project_file(root));
        if self.project_file.path == path {
            return;
        }
        let apply_count = self.project_file.apply_count;
        self.project_file = SettingsFile {
            // Ответы о прежнем проекте устарели.
            apply_count,
            ..SettingsFile::at(path)
        };
        // Правила пользователя от проекта не зависят и ещё пишутся.
        (self.added_rules).retain(|added_rule| added_rule.scope == SettingsScope::User);
        self.set_project_settings(ProjectSettings::default(), cx);
        self.publish_paths(cx);
        self.reread(SettingsScope::Project, Some(String::new()), cx);
    }

    /// Меняет список правил `scope`: он действует сразу, а потом пишется в файл.
    fn edit_rules(&mut self, scope: SettingsScope, edit: RuleEdit, cx: &mut Cx<Self>) -> bool {
        let Some(file) = self.file(scope).path.clone() else {
            let reason = match scope {
                SettingsScope::User => UiText::NoSettingsDir,
                SettingsScope::Project => UiText::NoProjectForRules,
            };
            cx.tell_failure(UiText::Settings, reason);

            return false;
        };
        if is_in_request(&file, &cx.views()) {
            cx.refuse(UiText::RequestReadOnly);

            return false;
        }
        // Список пишется целиком: пока файл проекта не прочитан, запись стёрла бы его правила.
        let is_unread = self.project_file.applied_text.is_none();
        if scope == SettingsScope::Project && is_unread && self.project_file.pending_saves == 0 {
            self.reread(scope, Some(String::new()), cx);
            cx.refuse(UiText::NotNow);

            return false;
        }
        let (old, new) = match scope {
            SettingsScope::User => {
                let Some(mut settings) = self.settings().map(|it| Settings::clone(it)) else {
                    return false;
                };
                let old = settings.file_rules.clone();
                if !edit.apply(&mut settings.file_rules) {
                    return false;
                }
                let new = settings.file_rules.clone();
                self.set_settings(settings, cx);

                (old, new)
            }
            SettingsScope::Project => {
                let mut settings = self.project_settings.clone();
                let old = settings.file_rules.clone();
                if !edit.apply(&mut settings.file_rules) {
                    return false;
                }
                let new = settings.file_rules.clone();
                self.set_project_settings(settings, cx);

                (old, new)
            }
        };
        self.file_mut(scope).has_unsaved_rules = true;
        self.save(
            SettingsWrite {
                file,
                scope,
                values: Vec::new(),
                rules: Some(RulesChange { old, new }),
            },
            cx,
        );

        true
    }

    fn add_rule_for_file(
        &mut self,
        (scope, rule): (SettingsScope, FileRule),
        path: PathBuf,
        cx: &mut Cx<Self>,
    ) {
        // Правило встаёт в конец: если файл уже подошёл под другое, действует то.
        let languages = self.languages_by_rules(scope, cx);
        let mut added_rule = AddedRule {
            scope,
            rule: rule.clone(),
            earlier_pattern: languages.matching_pattern(&path).map(str::to_owned),
            replaced_choices: BTreeMap::new(),
        };
        if self.edit_rules(scope, RuleEdit::Add(rule), cx) {
            let chosen_languages = &mut self.chosen_languages;
            let replaced_choices = chosen_languages.extract_if(.., |_, it| it.path == path);
            added_rule.replaced_choices = replaced_choices.collect();
            self.added_rules.push(added_rule);
            self.update_file_languages(cx);
        }
    }

    /// Правила записать не удалось: языки, которые уступили им, снова действуют у своих файлов.
    fn restore_choices(&mut self, unwritten: Vec<AddedRule>, cx: &mut Cx<Self>) {
        let replaced_choices = unwritten.into_iter().flat_map(|it| it.replaced_choices);
        for (opening_id, chosen) in replaced_choices {
            let text = cx.read::<Text>(&chosen.path);
            if text.is_some_and(|text| text.opening_id == opening_id) {
                self.chosen_languages.entry(opening_id).or_insert(chosen);
            }
        }
        self.update_file_languages(cx);
    }

    fn choose_language(&mut self, path: PathBuf, language: AssignedLanguage, cx: &mut Cx<Self>) {
        let Some(opening_id) = cx.read::<Text>(&path).map(|text| text.opening_id) else {
            return;
        };
        let chosen = ChosenLanguage { path, language };
        self.chosen_languages.insert(opening_id, chosen);
        self.update_file_languages(cx);
    }

    /// Выбранные языки следуют за своими текстами: переезжают вместе с ними и пропадают, когда их
    /// закрывают.
    fn sync_chosen_languages(&mut self, cx: &mut Cx<Self>) {
        if self.chosen_languages.is_empty() {
            return;
        }
        let texts = cx.ids::<Text>();
        let mut paths: BTreeMap<u64, PathBuf> = texts
            .filter_map(|path| Some((cx.read::<Text>(path)?.opening_id, path.clone())))
            .collect();
        self.chosen_languages.retain(|opening_id, chosen| {
            let path = paths.remove(opening_id);
            if let Some(path) = &path {
                chosen.path.clone_from(path);
            }

            path.is_some()
        });
        self.update_file_languages(cx);
    }

    /// Делает настройки `settings` действующими.
    fn set_settings(&mut self, settings: Settings, cx: &mut Cx<Self>) {
        self.user_file.apply_count += 1;
        if let Some(commands) = self.commands.get_mut(&(), cx) {
            *commands = ToolCommandsState::from(&settings);
        }
        if let Some(check_settings) = self.check_settings.get_mut(&(), cx) {
            *check_settings = CheckSettingsState::from(&settings);
        }
        if let Some(enabled_languages) = self.enabled_languages.get_mut(&(), cx) {
            let files = enabled_languages.languages.files.clone();
            enabled_languages.languages = LanguagesView::of_settings(&settings, files);
        }
        if let Some(applied_settings) = self.applied_settings.get_mut(&(), cx) {
            *applied_settings = AppliedSettings::new(settings, Some(applied_settings));
        }
        self.update_file_languages(cx);
    }

    /// Применяет текст файла настроек, если он отличается от применённого последним.
    fn apply_if_changed(&mut self, scope: SettingsScope, text: String, cx: &mut Cx<Self>) {
        if self.file(scope).applied_text.as_ref() != Some(&text) {
            self.apply(scope, text, true, cx);
        }
    }

    /// Применяет текст файла настроек; об ошибках в нём говорит, если `reports_problems`.
    fn apply(
        &mut self,
        scope: SettingsScope,
        text: String,
        reports_problems: bool,
        cx: &mut Cx<Self>,
    ) {
        match scope {
            SettingsScope::User => self.apply_user_settings(text, reports_problems, cx),
            SettingsScope::Project => {
                let (settings, problems) = settings::parse_project(&text);
                self.project_file.applied_text = Some(text);
                if reports_problems {
                    Self::report_problems(problems, &settings.unknown_keys, cx);
                }
                self.set_project_settings(settings, cx);
            }
        }
    }

    /// Первую ошибку разбора показывает в строке статуса, остальные и незнакомые ключи пишет в
    /// журнал.
    fn report_problems(problems: Vec<Wording>, unknown_keys: &[Wording], cx: &mut Cx<Self>) {
        for problem in problems.iter().skip(1).chain(unknown_keys) {
            log!("{problem}");
        }
        if let Some(problem) = problems.into_iter().next() {
            cx.tell(UiText::Settings, problem);
        }
    }

    /// Применяет настройки пользователя из текста `text`. Если сменился язык интерфейса, текст
    /// разбирается ещё раз, уже на новом: ошибки говорят на нём.
    fn apply_user_settings(&mut self, text: String, reports_problems: bool, cx: &mut Cx<Self>) {
        let (settings, problems) = settings::parse(&text);
        self.user_file.applied_text = Some(text);
        let unknown_keys = settings.unknown_keys.clone();
        let is_language_changed =
            (self.settings()).is_some_and(|current| current.ui_language != settings.ui_language);
        self.set_settings(settings, cx);
        if is_language_changed {
            return cx.send(ConfigMsg::LanguageChanged);
        }
        if reports_problems {
            Self::report_problems(problems, &unknown_keys, cx);
        }
    }

    /// Просит `Disk` записать значения в файл настроек пользователя.
    fn save_values(&mut self, values: Vec<(String, Option<String>)>, cx: &mut Cx<Self>) {
        let Some(file) = self.user_file.path.clone() else {
            return cx.tell_failure(UiText::Settings, UiText::NoSettingsDir);
        };
        self.save(SettingsWrite::values(file, values), cx);
    }

    fn save(&mut self, write: SettingsWrite, cx: &mut Cx<Self>) {
        // Записи идут по одной и всегда доводятся до конца: новый запрос на том же месте прежний не
        // отменяет. Ответы приходят по порядку, и текст более поздней записи содержит значения
        // более ранних.
        let scope = write.scope;
        let file = write.file.clone();
        let on_reply = move |reply| ConfigMsg::Stored {
            scope,
            file: file.clone(),
            reply,
        };
        cx.ask::<Disk>(DiskRequest::Settings(write), slots(scope).0, on_reply);
        self.file_mut(scope).pending_saves += 1;
    }

    /// Запись кончилась. Отказ показывает в строке статуса, а новый текст файла применяет, когда
    /// кончились все записи: в промежуточном нет значений следующих. Если файл открыт во вкладке,
    /// просит `Disk` проверить его. Правила, которые записать не удалось, больше не действуют.
    fn finish_save(
        &mut self,
        (scope, path): (SettingsScope, &Path),
        reply: Reply<DiskReply>,
        cx: &mut Cx<Self>,
    ) {
        let file = self.file_mut(scope);
        // Пока файл проекта писался, открыли другой проект: к его файлу ответ не относится.
        if file.path.as_deref() != Some(path) {
            if let Reply::Answered(DiskReply::Settings(Err(error))) = reply {
                cx.tell_failure(UiText::Settings, error);
            }
            return;
        }
        file.pending_saves = file.pending_saves.saturating_sub(1);
        match reply {
            Reply::Answered(DiskReply::Settings(Ok(text))) => file.saved_text = Some(text),
            Reply::Answered(DiskReply::Settings(Err(error))) => {
                cx.tell_failure(UiText::Settings, error);
            }
            Reply::Answered(DiskReply::ClosedFile(_)) | Reply::Withdrawn | Reply::ServiceReset => {}
        }
        if file.pending_saves > 0 {
            return;
        }
        let has_unsaved_rules = std::mem::take(&mut file.has_unsaved_rules);
        let (added_rules, other_rules): (Vec<_>, Vec<_>) = std::mem::take(&mut self.added_rules)
            .into_iter()
            .partition(|added_rule| added_rule.scope == scope);
        self.added_rules = other_rules;
        let Some(text) = self.file_mut(scope).saved_text.take() else {
            self.restore_choices(added_rules, cx);
            if has_unsaved_rules {
                self.file_mut(scope).applied_text = None;
                self.reread(scope, Some(String::new()), cx);
            }
            return;
        };
        // Ошибки в правилах видны рядом с ними, там, где их правят.
        self.apply(scope, text, !has_unsaved_rules, cx);
        let rules = match scope {
            SettingsScope::User => self.settings().map(|settings| &settings.file_rules),
            SettingsScope::Project => Some(&self.project_settings.file_rules),
        };
        let is_written = |added: &AddedRule| rules.is_some_and(|rules| rules.contains(&added.rule));
        let (written, unwritten): (Vec<_>, Vec<_>) = added_rules.into_iter().partition(is_written);
        self.restore_choices(unwritten, cx);
        for added_rule in written {
            let origin = Origin::new(ComponentId::Config, UiText::RuleAdded);
            self.offers.offer(&origin, vec![added_rule.scope]);
            cx.send(StatusMsg::Notify(added_rule.notice(origin)));
        }
        let file = self.file(scope).path.clone();
        if let Some(file) = file.filter(|file| cx.read::<Text>(file).is_some()) {
            cx.send(DiskMsg::Recheck(file));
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
        cx.tell(UiText::Settings, Phrase::CodeSizeIs(shown(size)));
        self.save_values(vec![("code_size".into(), Some(size.to_string()))], cx);
    }

    /// Открывает вкладку файла настроек; если файла нет - с образцом, а если нет каталога настроек,
    /// показывает отказ.
    fn open_file(&self, cx: &mut Cx<Self>) {
        let Some(path) = self.user_file.path.clone() else {
            return cx.tell_failure(UiText::Settings, UiText::NoSettingsDir);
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

    /// Открывает вкладку файла настроек проекта. Сам по себе он не появляется, даже пустым. Если его
    /// не удалось прочесть, почему, скажет вкладка.
    fn open_project_file(&self, cx: &mut Cx<Self>) {
        let is_missing = self.project_file.applied_text.as_deref() == Some("");
        let Some(path) = self.project_file.path.clone().filter(|_| !is_missing) else {
            return cx.refuse(UiText::NoProjectSettingsYet);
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
            (self.user_file.path.as_deref()).and_then(|file| Some(file.parent()?.join("checks")))
        else {
            return cx.tell_failure(UiText::Settings, UiText::NoSettingsDir);
        };
        let Some(sample) = shell::CHECK_SAMPLE else {
            return cx.tell_failure(UiText::Settings, UiText::Unsupported);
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
            self.apply_if_changed(SettingsScope::User, text.snapshot.text(), cx);
        }
    }

    /// Перечитывает файл настроек. Если его нет, берёт `missing`: `None` - настройки остаются
    /// прежними.
    fn reread(&self, scope: SettingsScope, missing: Option<String>, cx: &mut Cx<Self>) {
        let Some(file) = self.file(scope).path.clone() else {
            return;
        };
        let apply_count = self.file(scope).apply_count;
        let query = Query::new(WorkQueue::Reads, move |system| {
            match system.read_settings(&file) {
                Ok(text) => Ok(Some(text)),
                Err(error) if is_not_found(&error) => Ok(missing.clone()),
                Err(error) => {
                    Err(Failure::from(error).of(Phrase::NotRead(shown(visible_path(&file)))))
                }
            }
        });
        cx.query(query.in_slot(slots(scope).1), move |answer| {
            ConfigMsg::Reread(scope, apply_count, answer)
        });
    }

    /// Файл настроек, прочитанный с диска. Пока идёт запись, он не нужен: её итог новее. То же, если
    /// настройки сменили, пока он читался.
    fn file_reread(
        &mut self,
        (scope, apply_count): (SettingsScope, u64),
        answer: Answer<Result<Option<String>, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        let file = self.file(scope);
        if file.pending_saves > 0 || file.apply_count != apply_count {
            return;
        }
        match answer {
            Answer::Fresh(Ok(Some(text))) | Answer::Cached(Ok(Some(text))) => {
                self.apply_if_changed(scope, text, cx);
            }
            Answer::Fresh(Ok(None)) | Answer::Cached(Ok(None)) => {}
            Answer::Fresh(Err(error)) | Answer::Cached(Err(error)) => {
                // Файла не было, а теперь он есть, хотя что в нём, неизвестно.
                (self.file_mut(scope).applied_text).take_if(|text| text.is_empty());
                cx.tell_failure(UiText::Settings, error);
            }
            Answer::Failed => cx.tell_failure(UiText::Settings, UiText::InternalError),
        }
    }

    /// Файлы на диске сменились; `None` - сменилось что угодно.
    fn files_changed(&mut self, paths: Option<&[PathBuf]>, cx: &mut Cx<Self>) {
        // Настройки пользователя без файла остаются, какими были: он бывает стёрт на время.
        for (scope, missing) in [
            (SettingsScope::User, None),
            (SettingsScope::Project, Some(String::new())),
        ] {
            let path = self.file(scope).path.as_ref();
            if path.is_some_and(|path| paths.is_none_or(|paths| paths.contains(path))) {
                self.reread(scope, missing, cx);
            }
        }
    }
}

impl Component for Config {
    const ID: ComponentId = ComponentId::Config;
    const WATCHES: &'static [ViewTypeId] = &[ViewTypeId::Text, ViewTypeId::Project];
    type Msg = ConfigMsg;
    type Event = crate::exec::Never;

    fn handle(&mut self, msg: ConfigMsg, cx: &mut Cx<Self>) {
        match msg {
            #[cfg(test)]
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
                (self.user_file.path, self.home) = (file, home);
                self.publish_paths(cx);
                if let Some(applied_settings) = self.applied_settings.get_mut(&(), cx) {
                    applied_settings.display_path = display_path.into();
                }
            }
            ConfigMsg::Store(values) => self.save_values(values, cx),
            ConfigMsg::Stored { scope, file, reply } => self.finish_save((scope, &file), reply, cx),
            ConfigMsg::EditFileRules(scope, edit) => {
                if !self.edit_rules(scope, edit.clone(), cx) {
                    cx.send(SettingsScreenMsg::RulesRefused(scope, edit));
                }
            }
            ConfigMsg::AddRuleForFile { scope, rule, path } => {
                self.add_rule_for_file((scope, rule), path, cx);
            }
            ConfigMsg::ChooseLanguage(path, language) => self.choose_language(path, language, cx),
            ConfigMsg::OpenProjectFile => self.open_project_file(cx),
            ConfigMsg::OpenFile => self.open_file(cx),
            ConfigMsg::OpenCheck(path) => self.open_check(&path, cx),
            ConfigMsg::AddCheck => self.add_check(cx),
            ConfigMsg::Reread(scope, apply_count, answer) => {
                self.file_reread((scope, apply_count), answer, cx);
            }
            ConfigMsg::LanguageChanged => {
                let text = self.user_file.applied_text.take().unwrap_or_default();
                self.apply(SettingsScope::User, text, true, cx);
            }
        }
    }

    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Status(StatusEvent::ActionChosen { origin, action })
                if origin.component == ComponentId::Config =>
            {
                if let Some(scope) = self.offers.chosen(origin, *action) {
                    cx.send(SettingsScreenMsg::ShowFileRules(scope));
                }
            }
            Event::Disk(DiskEvent::Changed { all: true, .. }) => self.files_changed(None, cx),
            Event::Disk(DiskEvent::Changed { paths, .. }) => self.files_changed(Some(paths), cx),
            // Вкладку файла настроек пользователя применяет `sync_settings_tab`.
            Event::Disk(DiskEvent::Written {
                path,
                failure: None,
            }) if self.project_file.path.as_ref() == Some(path) => {
                self.reread(SettingsScope::Project, Some(String::new()), cx);
            }
            _ => {}
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Text(path) => {
                self.sync_chosen_languages(cx);
                if self.user_file.path.as_ref() == Some(path) {
                    self.sync_settings_tab(path, cx);
                }
            }
            ViewId::Project(()) => self.project_changed(cx),
            _ => {}
        }
    }

    /// Настройки, файлы, вкладка и выбранные языки остаются. Применённый текст забывается, поэтому
    /// файлы перечитываются и применяются заново.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Config {
            commands: std::mem::take(&mut self.commands),
            check_settings: std::mem::take(&mut self.check_settings),
            enabled_languages: std::mem::take(&mut self.enabled_languages),
            applied_settings: std::mem::take(&mut self.applied_settings),
            settings_paths: std::mem::take(&mut self.settings_paths),
            user_file: SettingsFile {
                apply_count: self.user_file.apply_count,
                ..SettingsFile::at(self.user_file.path.take())
            },
            project_file: SettingsFile {
                apply_count: self.project_file.apply_count,
                ..SettingsFile::at(self.project_file.path.take())
            },
            home: self.home.take(),
            tab: self.tab,
            project_settings: std::mem::take(&mut self.project_settings),
            chosen_languages: std::mem::take(&mut self.chosen_languages),
            ..Config::default()
        };
        for scope in [SettingsScope::User, SettingsScope::Project] {
            self.reread(scope, Some(String::new()), cx);
        }
    }
}
