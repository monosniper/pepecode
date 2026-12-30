use std::{collections::BTreeMap, ops::Range, path::PathBuf, sync::Arc};

use pepe_core::{Inlay, TextPosition};
use pepe_lib::hints::{hover::InfoLine, hover_names::HoverName};

use crate::exec::{
    ComponentId, SinglePublisher, UserInput, UserInputKind, ViewReader, ViewType,
    view::{AreaId, AreaKey},
};

/// Окошко подсказки о слове и замечания.
pub const HOVER_CARD: AreaKey = AreaKey {
    component: ComponentId::Hints,
    area: AreaId::InfoPopup,
};

/// Стоит ли указатель на окошке подсказки.
pub fn is_over_hover_card(views: &ViewReader) -> bool {
    views.hovered_spot(&HOVER_CARD).is_some()
}

/// Нажат ли один модификатор, пока указатель на окошке подсказки: с ним щёлкают по именам в ней, и
/// она остаётся.
pub fn is_modifier_over_card(input: &UserInput, views: &ViewReader) -> bool {
    input.kind == UserInputKind::Modifier && is_over_hover_card(views)
}

/// Места объявлений: файл и место в нём, столбец - в единицах UTF-16.
pub type Declarations = Vec<(PathBuf, TextPosition)>;

/// Подсказка о слове `word`: файл, начало слова `at`, ответ сервера в Markdown и строки карточки.
#[derive(Clone, Debug)]
pub struct HoverView {
    pub path: PathBuf,
    pub at: (usize, usize),
    pub text: String,
    pub lines: Arc<[InfoLine]>,
    pub word: String,
    /// Объявления имён подсказки, о которых уже спросили; пусто - объявления нет.
    pub declarations: BTreeMap<HoverName, Declarations>,
}

/// Строки получены из `text`, поэтому не сравниваются.
impl PartialEq for HoverView {
    fn eq(&self, other: &Self) -> bool {
        (&self.path, self.at, &self.text) == (&other.path, other.at, &other.text)
            && (&self.word, &self.declarations) == (&other.word, &other.declarations)
    }
}

pub struct Hover;

impl ViewType for Hover {
    type Publisher = SinglePublisher<super::Hints>;
    type Id = ();
    type Value = HoverView;
}

/// Подсказка параметров у места `at` текста `path`: выбранная сигнатура, диапазон текущего
/// параметра в ней и надпись с номером перегрузки.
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

/// Подсказки в коде по порядку мест; места относятся к тексту `revision`.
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

/// Имена частей структуры файла, в которых стоит курсор, начиная с внешней. Вид есть, пока у текста
/// показана полоса хлебных крошек.
pub struct Breadcrumbs;

impl ViewType for Breadcrumbs {
    type Publisher = SinglePublisher<super::Hints>;
    type Id = PathBuf;
    type Value = Vec<String>;
}
