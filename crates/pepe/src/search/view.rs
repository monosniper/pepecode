use std::time::Duration;

use crate::exec::{
    ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{AreaId, AreaKey, Stack, StackView},
};

/// Пауза после набранной буквы: поиск начинается, когда набор затих.
pub(crate) const TYPING_DELAY: Duration = Duration::from_millis(120);

/// Строка ввода над редактором.
pub const INPUT_LINE: AreaKey = AreaKey {
    component: ComponentId::Search,
    area: AreaId::InputLine,
};

/// Что ищет строка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SearchKind {
    /// В тексте активной вкладки.
    Find,
    /// По файлам проекта.
    Grep,
    /// Файл по имени.
    File,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PromptView {
    pub kind: SearchKind,
    pub text: String,
    /// Замена, если её поле открыто.
    pub replacement: Option<String>,
    /// Клавиши строки - у поля замены.
    pub replace_focused: bool,
    /// Включены ли учёт регистра, целое слово, регулярное выражение.
    pub switches: [bool; 3],
    /// Ошибка в выражении словами.
    pub pattern_error: Option<String>,
    /// Курсор и выделение поля с клавишами, в символах.
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
    /// Список под строкой; у поиска в тексте его нет.
    pub rows: Option<ResultsView>,
}

/// Список окошка поиска.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResultsView {
    pub count: usize,
    pub selected: usize,
    /// Место, в котором список встанет.
    pub top: f64,
    /// Номер перемены содержимого.
    pub version: u64,
}

/// Открытая строка поиска.
pub struct Prompt;

impl ViewType for Prompt {
    type Publisher = SinglePublisher<super::Search>;
    type Id = ();
    type Value = PromptView;
}

/// Ищут ли в тексте: открыта строка поиска в файле или окошко поиска по проекту.
pub fn is_searching(views: &ViewReader) -> bool {
    let finds = |line: &PromptView| line.kind != SearchKind::File;
    let open = |stack: &StackView| stack.order.contains(&INPUT_LINE);

    views.read::<Prompt>(&()).is_some_and(finds) && views.read::<Stack>(&()).is_some_and(open)
}
