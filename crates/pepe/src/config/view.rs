//! Виды настроек: включённые языки, оформление, раскладка клавиш и остальное, что читают
//! компоненты.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{IndentationLayer, Snapshot};
use pepe_lib::{
    config::settings::{Check, LanguageIndentation, ProjectSettings, Settings},
    format::{FormatSetting, FormatSource},
    keymap::Bindings,
    lang::{file_languages::FileLanguages, syntax::MAX_HIGHLIGHTED_SIZE},
    lsp::registry::{ServerOverride, has_server},
};
use pepe_ui::{
    draw::{CodeFontChoice, UiStyle},
    text::LanguageChoice,
};

use crate::exec::{SinglePublisher, ViewType};
pub use crate::system::{Language, LanguageChain};

/// Какие языки включены и на каких языках файлы.
#[derive(Clone, Debug, PartialEq)]
pub struct LanguagesView {
    /// Номера включённых модулей языков.
    enabled: BTreeSet<usize>,
    pub(super) files: FileLanguages,
}

impl LanguagesView {
    pub(super) fn of_modules(enabled: impl IntoIterator<Item = Language>) -> Self {
        LanguagesView {
            enabled: enabled.into_iter().map(Language::module).collect(),
            files: FileLanguages::default(),
        }
    }

    /// Включённые модули настроек `settings`. Выключается только язык с сервером: модуль без
    /// сервера включён, что бы ни стояло у него в настройках.
    pub(super) fn of_settings(settings: &Settings, files: FileLanguages) -> Self {
        let modules = settings.languages.iter().enumerate();
        let enabled = modules
            .filter(|&(module, &is_enabled)| is_enabled || !has_server(module, &settings.servers))
            .map(|(module, _)| module);

        LanguagesView {
            enabled: enabled.collect(),
            files,
        }
    }

    /// То же, но модуль языка `language` переключён.
    #[cfg(test)]
    pub(super) fn with_toggled(&self, language: Language) -> Self {
        let mut enabled = self.enabled.clone();
        if !enabled.remove(&language.module()) {
            enabled.insert(language.module());
        }

        LanguagesView {
            enabled,
            files: self.files.clone(),
        }
    }

    pub fn has(&self, language: Language) -> bool {
        self.enabled.contains(&language.module())
    }

    /// Языки файла `path` с текстом `text`; `None` и тогда, когда модуль внешнего языка выключен.
    pub fn chain_of(&self, path: &Path, text: &Snapshot) -> Option<LanguageChain> {
        (self.files.chain_of(path, text)).filter(|languages| self.has(languages.main()))
    }

    /// Номера включённых модулей.
    pub fn enabled_modules(&self) -> &BTreeSet<usize> {
        &self.enabled
    }

    /// Языки файлов без учёта того, какие модули включены.
    pub fn files(&self) -> &FileLanguages {
        &self.files
    }

    /// Наибольший файл `path`, который подсвечивается; `None` - языка у файла нет, каким бы ни был
    /// текст.
    pub fn size_limit(&self, path: &Path) -> Option<usize> {
        match self.files.depends_on_text(path) {
            true => Some(MAX_HIGHLIGHTED_SIZE),
            false => self.language_of(path).map(Language::limit),
        }
    }

    /// Язык файла `path`, насколько его видно без текста; `None` и тогда, когда модуль языка
    /// выключен.
    pub fn language_of(&self, path: &Path) -> Option<Language> {
        (self.files.language_of(path)).filter(|&language| self.has(language))
    }
}

/// Оформление интерфейса: цвета, масштабы и подписи клавиш.
pub struct Style;

impl ViewType for Style {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = Arc<UiStyle>;
}

/// Раскладка клавиш: умолчания и переопределения пользователя.
pub struct Keymap;

impl ViewType for Keymap {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = Arc<Bindings>;
}

/// Язык интерфейса из настроек. Когда он меняется, исполнитель вычисляет все виды заново.
pub struct UiLanguageSetting;

impl ViewType for UiLanguageSetting {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = LanguageChoice;
}

/// Шрифт кода и лигатуры из настроек. Когда он меняется, исполнитель меняет шрифт и вычисляет все
/// виды заново.
pub struct CodeFontSetting;

impl ViewType for CodeFontSetting {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = CodeFontChoice;
}

/// Переносятся ли строки текстов по ширине.
pub struct WrapSetting;

impl ViewType for WrapSetting {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = bool;
}

/// Отступы из файла настроек: общий и по модулям языков.
#[derive(Clone, Debug, PartialEq)]
pub struct IndentationSettingView {
    pub(super) common: IndentationLayer,
    pub(super) by_module: Arc<[LanguageIndentation]>,
    pub(super) files: FileLanguages,
}

impl IndentationSettingView {
    /// Отступ файла `path` с текстом `text`: заданный его языку поверх общего. У шаблона это язык
    /// результата. Язык действует и выключенный: он выключает подсветку и сервер, а не отступы.
    pub fn of_file(&self, path: &Path, text: &Snapshot) -> IndentationLayer {
        let language = (self.files.chain_of(path, text)).map(|languages| languages.innermost());
        let of_language = language.map(|language| self.by_module[language.module()]);

        of_language.unwrap_or_default().over(self.common)
    }

    /// Отступ, принятый в языке файла `path`: он действует, когда об отступе не говорит больше
    /// ничто.
    pub fn language_default(&self, path: &Path, text: &Snapshot) -> IndentationLayer {
        let languages = self.files.chain_of(path, text);

        languages.map_or_else(IndentationLayer::default, |languages| {
            languages.innermost().indentation()
        })
    }
}

pub struct IndentationSetting;

impl ViewType for IndentationSetting {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = IndentationSettingView;
}

/// Форматирование модулей языков из файла настроек.
#[derive(Clone, Debug, PartialEq)]
pub struct FormatSettingsView {
    pub(super) by_module: Arc<[FormatSetting]>,
    pub(super) servers: Arc<[ServerOverride]>,
    pub(super) files: FileLanguages,
}

/// Чем и когда форматируется файл.
#[derive(Clone, Debug, PartialEq)]
pub struct FileFormat {
    pub language: Language,
    /// `None` - нечем: ни в языке, ни в настройках ничего не сказано.
    pub source: Option<FormatSource>,
    pub on_save: bool,
}

impl FormatSettingsView {
    /// Форматирование файла `path`. Язык действует и выключенный: он выключает подсветку и сервер.
    pub fn of_file(&self, path: &Path) -> Option<FileFormat> {
        (self.files.language_of(path)).map(|language| self.of_language(language))
    }

    fn of_language(&self, language: Language) -> FileFormat {
        let setting = &self.by_module[language.module()];

        FileFormat {
            language,
            source: format_source(language, setting, &self.servers),
            on_save: setting.on_save,
        }
    }
}

/// Чем форматируется язык `language`; `None` - нечем.
pub fn format_source(
    language: Language,
    setting: &FormatSetting,
    servers: &[ServerOverride],
) -> Option<FormatSource> {
    let by_server = || has_server(language.module(), servers).then_some(FormatSource::Server);

    setting.source_for(language).or_else(by_server)
}

pub struct FormatSettings;

impl ViewType for FormatSettings {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = FormatSettingsView;
}

/// Красить ли директории, внутри которых есть изменения.
pub struct ChangedFoldersSetting;

impl ViewType for ChangedFoldersSetting {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = bool;
}

/// Отмечать ли в тексте невидимые символы.
pub struct InvisiblesSetting;

impl ViewType for InvisiblesSetting {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = bool;
}

pub struct InlaySetting;

impl ViewType for InlaySetting {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = bool;
}

/// Действующие настройки целиком и путь их файла для показа на экране настроек (домашний каталог -
/// `~`).
#[derive(Clone, Debug)]
pub struct CurrentSettingsView {
    pub settings: Arc<Settings>,
    pub file: Arc<str>,
    /// Настройки открытого проекта; `None` - проекта нет.
    pub project: Option<ProjectSettingsView>,
}

/// Настройки проекта и путь их файла для показа: от имени директории проекта.
#[derive(Clone, Debug)]
pub struct ProjectSettingsView {
    pub settings: Arc<ProjectSettings>,
    pub file: Arc<str>,
}

/// Как и настройки пользователя, сравниваются по адресу.
impl PartialEq for ProjectSettingsView {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.settings, &other.settings) && self.file == other.file
    }
}

/// Файлы настроек пользователя и проекта, есть они или нет: за их каталогами следит `Disk`.
pub struct SettingsFiles;

impl ViewType for SettingsFiles {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = Vec<PathBuf>;
}

/// Настройки сравниваются по адресу: новые всегда считаются другими.
impl PartialEq for CurrentSettingsView {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.settings, &other.settings)
            && self.file == other.file
            && self.project == other.project
    }
}

pub struct CurrentSettings;

impl ViewType for CurrentSettings {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = CurrentSettingsView;
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolCommandsView {
    /// Серверы языков из настроек пользователя по номерам модулей языков.
    pub servers: Arc<[ServerOverride]>,
    /// Путь программы `git-lfs`; пустой - она ищется в `PATH`.
    pub git_lfs: String,
}

pub struct ToolCommands;

impl ViewType for ToolCommands {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = ToolCommandsView;
}

pub struct Languages;

impl ViewType for Languages {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = LanguagesView;
}

/// Проверки кода из настроек пользователя и какие файлы они проверяют.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CheckSettingsView {
    pub list: Arc<[Check]>,
    /// Проверяется весь проект, а не только изменённые файлы.
    pub whole_project: bool,
}

pub struct CheckSettings;

impl ViewType for CheckSettings {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = CheckSettingsView;
}
