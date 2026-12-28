use std::time::Duration;

use crate::exec::{
    ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{AreaId, AreaKey, Stack, StackView},
};

/// Сколько ждать после набранной буквы, прежде чем искать.
pub(crate) const TYPING_DELAY: Duration = Duration::from_millis(120);

/// Область строки поиска и её окошек.
pub const INPUT_LINE: AreaKey = AreaKey {
    component: ComponentId::Search,
    area: AreaId::InputLine,
};

/// Список под полем директории или маски.
pub const SCOPE_LIST: AreaKey = AreaKey {
    component: ComponentId::Search,
    area: AreaId::ScopeList,
};

/// Сколько масок и директорий помнится.
pub(crate) const MAX_RECENT_SCOPES: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SearchKind {
    /// В тексте активной вкладки.
    Find,
    /// По файлам проекта.
    Grep,
    /// Файл по имени.
    File,
    /// Символ проекта по имени.
    Symbol,
    /// Символ файла активной панели по имени.
    FileSymbol,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PromptView {
    pub kind: SearchKind,
    pub text: String,
    /// Замена, если её поле открыто.
    pub replacement: Option<String>,
    /// Фокус в поле замены, а не в поле искомого.
    pub replace_focused: bool,
    /// Включены ли учёт регистра, целое слово, регулярное выражение.
    pub switches: [bool; 3],
    /// Описание ошибки в регулярном выражении.
    pub pattern_error: Option<String>,
    /// Курсор и выделение поля с фокусом, в символах.
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
    /// Список под строкой; у поиска в тексте его нет.
    pub rows: Option<ResultsView>,
    /// Где ищут по проекту словами плашки; пусто - везде.
    pub scope: String,
    /// Номер поля с фокусом: искомое, замена, директория, маска.
    pub focused_field: usize,
}

/// Недавние маски файла и директории поиска по проекту, новые первыми.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecentScopesView {
    pub masks: Vec<String>,
    /// Пути от корня проекта.
    pub directories: Vec<String>,
}

pub struct RecentScopes;

impl ViewType for RecentScopes {
    type Publisher = SinglePublisher<super::Search>;
    type Id = ();
    type Value = RecentScopesView;
}

/// Список окошка поиска.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResultsView {
    pub count: usize,
    pub selected: usize,
    /// Место, где список остановится после прокрутки.
    pub top: f64,
    /// Увеличивается, когда меняется содержимое списка.
    pub version: u64,
}

/// Открытая строка поиска.
pub struct Prompt;

impl ViewType for Prompt {
    type Publisher = SinglePublisher<super::Search>;
    type Id = ();
    type Value = PromptView;
}

/// Открыта ли строка поиска в файле или окошко поиска по проекту.
pub fn is_searching(views: &ViewReader) -> bool {
    let searches_text =
        |line: &PromptView| matches!(line.kind, SearchKind::Find | SearchKind::Grep);
    let is_open = |stack: &StackView| stack.order.contains(&INPUT_LINE);

    views.read::<Prompt>(&()).is_some_and(searches_text)
        && views.read::<Stack>(&()).is_some_and(is_open)
}
