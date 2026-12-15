//! Включённые языки и правило "в каком языке путь".

use std::{collections::BTreeSet, path::Path};

use crate::exec::{Key, One};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Language {
    Rust,
    Python,
}

impl Language {
    fn of(path: &Path) -> Option<Language> {
        match path.extension()?.to_str()? {
            "rs" => Some(Language::Rust),
            "py" => Some(Language::Python),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LanguagesView(BTreeSet<Language>);

impl LanguagesView {
    pub(super) fn of_modules(on: impl IntoIterator<Item = Language>) -> Self {
        LanguagesView(on.into_iter().collect())
    }

    pub(super) fn flip(&mut self, language: Language) {
        if !self.0.remove(&language) {
            self.0.insert(language);
        }
    }

    pub fn has(&self, language: Language) -> bool {
        self.0.contains(&language)
    }

    /// Язык файла `path`; модуль выключен - языка нет.
    pub fn of(&self, path: &Path) -> Option<Language> {
        Language::of(path).filter(|&language| self.has(language))
    }
}

pub struct Languages;

impl Key for Languages {
    type Pub = One<super::Config>;
    type Id = ();
    type Value = LanguagesView;
}
