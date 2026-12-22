use std::{ops::Range, path::PathBuf, sync::Arc};

use pepe_core::{Inlay, TextPosition};
use pepe_lib::hints::hover::InfoLine;

use crate::exec::{SinglePublisher, ViewType};

/// Показанная подсказка о слове: файл, начало слова, разметка ответа и её строки.
#[derive(Clone, Debug)]
pub struct HoverView {
    pub path: PathBuf,
    pub at: (usize, usize),
    pub text: String,
    pub lines: Arc<[InfoLine]>,
}

/// Строки - из разметки.
impl PartialEq for HoverView {
    fn eq(&self, other: &Self) -> bool {
        (&self.path, self.at, &self.text) == (&other.path, other.at, &other.text)
    }
}

pub struct Hover;

impl ViewType for Hover {
    type Publisher = SinglePublisher<super::Hints>;
    type Id = ();
    type Value = HoverView;
}

/// Подсказка параметров у места `at` текста `path`: подпись выбранной сигнатуры, текущий параметр в
/// ней и номер перегрузки словами.
#[derive(Clone, Debug, PartialEq)]
pub struct SignatureHintView {
    pub path: PathBuf,
    pub at: TextPosition,
    pub label: String,
    pub active: Option<Range<usize>>,
    pub hint: String,
    /// Перегрузок больше одной.
    pub overloads: bool,
}

pub struct SignatureHint;

impl ViewType for SignatureHint {
    type Publisher = SinglePublisher<super::Hints>;
    type Id = ();
    type Value = SignatureHintView;
}

/// Подсказки в коде текста: номер текста их мест и подсказки по порядку мест.
#[derive(Clone, Debug, PartialEq)]
pub struct InlayHintsView {
    pub revision: u64,
    pub list: Arc<[Inlay]>,
}

pub struct InlayHints;

impl ViewType for InlayHints {
    type Publisher = SinglePublisher<super::Hints>;
    type Id = PathBuf;
    type Value = InlayHintsView;
}

/// Части структуры файла у курсора показанного текста от внешней; вид есть, пока у текста
/// полоса хлебных крошек.
pub struct Breadcrumbs;

impl ViewType for Breadcrumbs {
    type Publisher = SinglePublisher<super::Hints>;
    type Id = PathBuf;
    type Value = Vec<String>;
}
