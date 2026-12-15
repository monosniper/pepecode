//! Включённые языки и правило "в каком языке путь".

use std::{collections::BTreeSet, path::Path};

use crate::exec::{Key, One};
pub use crate::world::Language;

fn language_of(path: &Path) -> Option<Language> {
    match path.extension()?.to_str()? {
        "rs" => Some(Language::Rust),
        "py" => Some(Language::Python),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LanguagesView(BTreeSet<Language>);

impl LanguagesView {
    pub(super) fn of_modules(on: impl IntoIterator<Item = Language>) -> Self {
        LanguagesView(on.into_iter().collect())
    }

    /// Те же модули, а `language` - наоборот.
    pub(super) fn flipped(&self, language: Language) -> Self {
        let mut on = self.0.clone();
        if !on.remove(&language) {
            on.insert(language);
        }

        LanguagesView(on)
    }

    pub fn has(&self, language: Language) -> bool {
        self.0.contains(&language)
    }

    /// Язык файла `path`; модуль выключен - языка нет.
    pub fn of(&self, path: &Path) -> Option<Language> {
        language_of(path).filter(|&language| self.has(language))
    }
}

pub struct Languages;

impl Key for Languages {
    type Pub = One<super::Config>;
    type Id = ();
    type Value = LanguagesView;
}
