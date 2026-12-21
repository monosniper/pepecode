use crate::{
    exec::{
        SinglePublisher, ViewReader, ViewType,
        view::{Stack, StackView},
    },
    layout::view::PROMPT,
};

/// Что ищет строка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// В тексте активной вкладки.
    Find,
    /// По файлам проекта.
    Grep,
    /// Файл по имени.
    File,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PromptView {
    pub kind: Kind,
    pub text: String,
    /// Замена, если её поле открыто.
    pub with: Option<String>,
    /// Клавиши строки - у поля замены.
    pub on_replace: bool,
    /// Включены ли учёт регистра, целое слово, регулярное выражение.
    pub switches: [bool; 3],
    /// Ошибка в выражении словами.
    pub bad: Option<String>,
    /// Курсор и выделение поля с клавишами, в символах.
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
    /// Список под строкой; у поиска в тексте его нет.
    pub rows: Option<RowsView>,
}

/// Список окошка поиска.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowsView {
    pub count: usize,
    pub picked: usize,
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
pub fn searching(seen: &ViewReader) -> bool {
    let finds = |line: &PromptView| line.kind != Kind::File;
    let open = |stack: &StackView| stack.order.contains(&PROMPT);

    seen.read::<Prompt>(&()).is_some_and(finds) && seen.read::<Stack>(&()).is_some_and(open)
}
