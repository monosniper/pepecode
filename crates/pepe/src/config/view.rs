//! Включённые языки и правило "в каком языке путь".

use std::{collections::BTreeSet, path::Path, sync::Arc};

use pepe_lib::{
    config::settings::{Check, Settings},
    keymap::Bindings,
    lsp::registry::ServerOverride,
};
use pepe_ui::draw::UiStyle;

use crate::exec::{SinglePublisher, ViewType};
pub use crate::system::Language;

/// Номера включённых модулей языков.
#[derive(Clone, Debug, PartialEq)]
pub struct LanguagesView(BTreeSet<usize>);

impl LanguagesView {
    pub(super) fn of_modules(on: impl IntoIterator<Item = Language>) -> Self {
        LanguagesView(on.into_iter().map(Language::module).collect())
    }

    /// Модули по номерам: включён ли каждый.
    pub(super) fn of_settings(on: &[bool]) -> Self {
        let known = on.iter().enumerate();

        LanguagesView(known.filter_map(|(at, &on)| on.then_some(at)).collect())
    }

    /// Те же модули, а `language` - наоборот.
    pub(super) fn with_toggled(&self, language: Language) -> Self {
        let mut on = self.0.clone();
        if !on.remove(&language.module()) {
            on.insert(language.module());
        }

        LanguagesView(on)
    }

    pub fn has(&self, language: Language) -> bool {
        self.0.contains(&language.module())
    }

    /// Язык файла `path`; модуль выключен - языка нет.
    #[expect(clippy::disallowed_methods, reason = "дом правила")]
    pub fn language_of(&self, path: &Path) -> Option<Language> {
        Language::of(path).filter(|&language| self.has(language))
    }
}

/// Вид интерфейса: цвета, размеры с масштабом окна, подписи клавиш.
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

/// Переносятся ли строки текстов по ширине.
pub struct WrapSetting;

impl ViewType for WrapSetting {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = bool;
}

/// Папки с изменениями внутри - цветом изменённого.
pub struct ChangedFoldersSetting;

impl ViewType for ChangedFoldersSetting {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = bool;
}

/// Показываются ли подсказки в коде.
pub struct InlaySetting;

impl ViewType for InlaySetting {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = bool;
}

/// Действующие настройки целиком и путь их файла для показа (дом - `~`): экран настроек.
#[derive(Clone, Debug)]
pub struct CurrentSettingsView {
    pub settings: Arc<Settings>,
    pub file: Arc<str>,
}

/// Сравнивается по месту: новые настройки - всегда новое значение.
impl PartialEq for CurrentSettingsView {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.settings, &other.settings) && self.file == other.file
    }
}

pub struct CurrentSettings;

impl ViewType for CurrentSettings {
    type Publisher = SinglePublisher<super::Config>;
    type Id = ();
    type Value = CurrentSettingsView;
}

/// Команды программ из настроек.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCommandsView {
    /// Свои записи серверов по номерам модулей языков.
    pub servers: Arc<[ServerOverride]>,
    /// Команда чата.
    pub claude: String,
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

/// Свои проверки кода из настроек и их область.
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
