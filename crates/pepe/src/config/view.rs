//! Включённые языки и правило "в каком языке путь".

use std::{collections::BTreeSet, path::Path, sync::Arc};

use pepe_lib::{
    config::settings::{Check, Settings},
    keymap::Bindings,
    lsp::registry::Custom,
};
use pepe_ui::draw::Look;

use crate::exec::{Key, One};
pub use crate::world::Language;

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
    pub(super) fn flipped(&self, language: Language) -> Self {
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
    pub fn of(&self, path: &Path) -> Option<Language> {
        Language::of(path).filter(|&language| self.has(language))
    }
}

/// Вид интерфейса: цвета, размеры с масштабом окна, подписи клавиш.
pub struct Style;

impl Key for Style {
    type Pub = One<super::Config>;
    type Id = ();
    type Value = Arc<Look>;
}

/// Раскладка клавиш: умолчания и переопределения пользователя.
pub struct Keymap;

impl Key for Keymap {
    type Pub = One<super::Config>;
    type Id = ();
    type Value = Arc<Bindings>;
}

/// Переносятся ли строки текстов по ширине.
pub struct Wraps;

impl Key for Wraps {
    type Pub = One<super::Config>;
    type Id = ();
    type Value = bool;
}

/// Папки с изменениями внутри - цветом изменённого.
pub struct ChangedFolders;

impl Key for ChangedFolders {
    type Pub = One<super::Config>;
    type Id = ();
    type Value = bool;
}

/// Показываются ли подсказки в коде.
pub struct InlaySetting;

impl Key for InlaySetting {
    type Pub = One<super::Config>;
    type Id = ();
    type Value = bool;
}

/// Действующие настройки целиком и путь их файла для показа (дом - `~`): экран настроек.
#[derive(Clone, Debug)]
pub struct TuningView {
    pub settings: Arc<Settings>,
    pub file: Arc<str>,
}

/// Сравнивается по месту: новые настройки - всегда новое значение.
impl PartialEq for TuningView {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.settings, &other.settings) && self.file == other.file
    }
}

pub struct Tuning;

impl Key for Tuning {
    type Pub = One<super::Config>;
    type Id = ();
    type Value = TuningView;
}

/// Команды программ из настроек.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolsView {
    /// Свои записи серверов по номерам модулей языков.
    pub servers: Arc<[Custom]>,
    /// Команда чата.
    pub claude: String,
}

pub struct Tools;

impl Key for Tools {
    type Pub = One<super::Config>;
    type Id = ();
    type Value = ToolsView;
}

pub struct Languages;

impl Key for Languages {
    type Pub = One<super::Config>;
    type Id = ();
    type Value = LanguagesView;
}

/// Свои проверки кода из настроек и их область.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChecksView {
    pub list: Arc<[Check]>,
    /// Проверяется весь проект, а не только изменённые файлы.
    pub whole: bool,
}

pub struct Checks;

impl Key for Checks {
    type Pub = One<super::Config>;
    type Id = ();
    type Value = ChecksView;
}
