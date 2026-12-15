//! Опубликованное серверов языка.

use std::{path::PathBuf, sync::Arc};

use crate::{
    config::view::Language,
    exec::{Key, One},
};

/// Замечания к нынешнему тексту файла: номера строк рядом с общими текстами.
#[derive(Clone, Debug)]
pub struct ProblemsView {
    /// Строка и номер текста замечания.
    pub(super) lines: Vec<(usize, usize)>,
    pub(super) texts: Arc<[String]>,
}

impl ProblemsView {
    pub fn iter(&self) -> impl Iterator<Item = (usize, &str)> {
        let text = |&(line, at): &(usize, usize)| (line, &*self.texts[at]);

        self.lines.iter().map(text)
    }
}

/// Тексты сравниваются по куску, а не по содержимому.
impl PartialEq for ProblemsView {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.texts, &other.texts) && self.lines == other.lines
    }
}

pub struct Problems;

impl Key for Problems {
    type Pub = One<super::Servers>;
    type Id = PathBuf;
    type Value = ProblemsView;
}

/// Имя сервера языка, который готов к вопросам.
pub struct Served;

impl Key for Served {
    type Pub = One<super::Servers>;
    type Id = Language;
    type Value = String;
}

/// Строение текста `revision`.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineView {
    pub revision: u64,
    pub text: Option<String>,
}

pub struct Outline;

impl Key for Outline {
    type Pub = One<super::Servers>;
    type Id = PathBuf;
    type Value = OutlineView;
}
