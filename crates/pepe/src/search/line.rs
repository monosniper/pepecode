//! Открытая строка поиска: её поля, переключатели, искомое, список под ней и её виды.

use std::sync::Arc;

use pepe_core::{PatternError, Query, SearchFlags};
use pepe_ui::{
    draw::{
        InputView,
        buttons::SearchToggle,
        parts::{DIRECTORY_FIELD, MASK_FIELD, switch_states},
    },
    text::Phrase,
};

use super::{
    TextSearch,
    file_symbols::FileSymbolSearch,
    files::FileSearch,
    grep::ProjectSearch,
    paint,
    symbols::SymbolSearch,
    view::{Prompt, PromptView, ResultsView, SearchKind},
};
use crate::{
    exec::{
        ComputeView, TrackingReader,
        input::{Context, KeyAction},
        view::{Area, AreaKind, AreaView, KeyHandling, OpenCause, Place, PlaceView},
    },
    panes::view::{PaneRects, ShownFiles},
    widget::{
        concat_actions,
        field::{self, Field},
        list::List,
    },
};

/// Искомое, с которым открывается строка.
pub(super) enum StartQuery {
    /// Выделенное в тексте; в поле оно выделено целиком.
    Selected(String),
    /// Прежнее, а у окошек поиска по имени пустое.
    Former(String),
}

impl Default for StartQuery {
    fn default() -> Self {
        StartQuery::Former(String::new())
    }
}

pub(super) struct SearchLine {
    /// Номер строки: по нему прочитанное из буфера обмена попадает в ту строку, что его просила.
    pub(super) number: u64,
    cause: OpenCause,
    pub(super) query_field: Field,
    /// Поле замены; `None`, если оно закрыто.
    pub(super) replacement_field: Option<Field>,
    /// Фокус в поле замены, а не в поле искомого.
    pub(super) replace_focused: bool,
    pub(super) flags: SearchFlags,
    /// Искомое; `None`, если набрано пусто или с ошибкой.
    pub(super) query: Option<Arc<Query>>,
    pub(super) pattern_error: Option<PatternError>,
    pub(super) mode: SearchMode,
}

pub(super) enum SearchMode {
    Find(TextSearch),
    File(FileSearch),
    Grep(Box<ProjectSearch>),
    Symbol(SymbolSearch),
    FileSymbol(FileSymbolSearch),
}

impl SearchMode {
    /// Список окошка поиска по имени: сам он, сколько в нём строк и номер содержимого.
    pub(super) fn name_list(&self) -> Option<(&List, usize, u64)> {
        match self {
            SearchMode::Find(_) | SearchMode::Grep(_) => None,
            SearchMode::File(files) => Some((&files.list, files.rows.len(), files.version)),
            SearchMode::Symbol(symbols) => {
                Some((&symbols.list, symbols.rows.len(), symbols.version))
            }
            SearchMode::FileSymbol(symbols) => {
                Some((&symbols.list, symbols.rows.len(), symbols.version))
            }
        }
    }

    pub(super) fn name_list_mut(&mut self) -> Option<&mut List> {
        match self {
            SearchMode::Find(_) | SearchMode::Grep(_) => None,
            SearchMode::File(files) => Some(&mut files.list),
            SearchMode::Symbol(symbols) => Some(&mut symbols.list),
            SearchMode::FileSymbol(symbols) => Some(&mut symbols.list),
        }
    }
}

/// Действия строк, у которых есть переключатели и поле замены, без действий самого поля.
const COMMON_ACTIONS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::FindNextFile,
    KeyAction::FindPrevFile,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::FindSelectFound,
    KeyAction::FocusNext,
    KeyAction::FocusPrev,
    KeyAction::FindCase,
    KeyAction::FindWord,
    KeyAction::FindRegex,
];
const FIND_OWN_ACTIONS: &[KeyAction] = &[
    KeyAction::FindInFile,
    KeyAction::ReplaceInFile,
    KeyAction::FindNext,
    KeyAction::FindPrev,
];
const PAGE_ACTIONS: &[KeyAction] = &[KeyAction::ListPageUp, KeyAction::ListPageDown];
const GREP_OWN_ACTIONS: &[KeyAction] = &[
    KeyAction::FindProject,
    KeyAction::ReplaceProject,
    KeyAction::FindDirectory,
    KeyAction::FindMask,
    KeyAction::FindOpen,
];
/// Действия окошек поиска по имени, кроме того, что их открывает.
const NAME_ACTIONS: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::FindNextFile,
    KeyAction::FindPrevFile,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::FindSelectFound,
];
const FIND_ACTIONS: &[KeyAction] = &concat_actions::<
    { FIND_OWN_ACTIONS.len() + COMMON_ACTIONS.len() + field::ACTS.len() },
>(&[FIND_OWN_ACTIONS, COMMON_ACTIONS, field::ACTS]);
const GREP_ACTIONS: &[KeyAction] =
    &concat_actions::<
        { GREP_OWN_ACTIONS.len() + PAGE_ACTIONS.len() + COMMON_ACTIONS.len() + field::ACTS.len() },
    >(&[GREP_OWN_ACTIONS, PAGE_ACTIONS, COMMON_ACTIONS, field::ACTS]);
const FILE_ACTIONS: &[KeyAction] =
    &concat_actions::<{ 1 + NAME_ACTIONS.len() + PAGE_ACTIONS.len() + field::ACTS.len() }>(&[
        &[KeyAction::FindFile],
        NAME_ACTIONS,
        PAGE_ACTIONS,
        field::ACTS,
    ]);
const SYMBOL_ACTIONS: &[KeyAction] =
    &concat_actions::<{ 1 + NAME_ACTIONS.len() + PAGE_ACTIONS.len() + field::ACTS.len() }>(&[
        &[KeyAction::FindSymbol],
        NAME_ACTIONS,
        PAGE_ACTIONS,
        field::ACTS,
    ]);
const FILE_SYMBOL_ACTIONS: &[KeyAction] =
    &concat_actions::<{ 1 + NAME_ACTIONS.len() + PAGE_ACTIONS.len() + field::ACTS.len() }>(&[
        &[KeyAction::FindSymbolInFile],
        NAME_ACTIONS,
        PAGE_ACTIONS,
        field::ACTS,
    ]);

/// Действия строки, пока фокус в предпросмотре.
const PREVIEW_ACTIONS: &[KeyAction] = &[KeyAction::CommonCancel, KeyAction::FindOpen];

/// Открытие найденного по проекту: удержание клавиши его не повторяет.
const NO_REPEAT_ACTIONS: &[KeyAction] = &[
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::FindSelectFound,
    KeyAction::FindOpen,
];

/// Действия всех видов строки: для теста раскладки клавиш.
#[cfg(test)]
pub(crate) const ACTS: [&[KeyAction]; 5] = [
    FIND_ACTIONS,
    GREP_ACTIONS,
    FILE_ACTIONS,
    SYMBOL_ACTIONS,
    FILE_SYMBOL_ACTIONS,
];

impl SearchLine {
    pub(super) fn new(
        (number, cause): (u64, OpenCause),
        query: StartQuery,
        replacement: Option<String>,
        flags: SearchFlags,
        mode: SearchMode,
    ) -> Self {
        SearchLine {
            number,
            cause,
            query_field: match query {
                StartQuery::Selected(text) => Field::new_selected(text),
                StartQuery::Former(text) => Field::new(text),
            },
            // Пустое поле замены получает фокус сразу.
            replace_focused: replacement.as_ref().is_some_and(String::is_empty),
            replacement_field: replacement.map(Field::new),
            flags,
            query: None,
            pattern_error: None,
            mode,
        }
    }

    pub(super) fn kind(&self) -> SearchKind {
        match self.mode {
            SearchMode::Find(_) => SearchKind::Find,
            SearchMode::File(_) => SearchKind::File,
            SearchMode::Grep(_) => SearchKind::Grep,
            SearchMode::Symbol(_) => SearchKind::Symbol,
            SearchMode::FileSymbol(_) => SearchKind::FileSymbol,
        }
    }

    /// Поле `id`: искомое (0), замена (1), директория или маска.
    pub(super) fn field(&self, id: usize) -> &Field {
        match (id, &self.replacement_field, &self.mode) {
            (1, Some(field), _) => field,
            (DIRECTORY_FIELD, _, SearchMode::Grep(grep)) => &grep.scope.directory_field,
            (MASK_FIELD, _, SearchMode::Grep(grep)) => &grep.scope.mask_field,
            _ => &self.query_field,
        }
    }

    pub(super) fn field_mut(&mut self, id: usize) -> &mut Field {
        match (id, &mut self.replacement_field, &mut self.mode) {
            (1, Some(field), _) => field,
            (DIRECTORY_FIELD, _, SearchMode::Grep(grep)) => &mut grep.scope.directory_field,
            (MASK_FIELD, _, SearchMode::Grep(grep)) => &mut grep.scope.mask_field,
            _ => &mut self.query_field,
        }
    }

    /// Номер поля с фокусом.
    pub(super) fn focused_id(&self) -> usize {
        let scope_field = match &self.mode {
            SearchMode::Grep(grep) => grep.scope.focus,
            _ => None,
        };

        scope_field.unwrap_or(usize::from(self.replace_focused))
    }

    /// Составляет искомое по набранному и переключателям.
    pub(super) fn update_query(&mut self) {
        (self.query, self.pattern_error) = match self.query_field.text() {
            "" => (None, None),
            text => match Query::new(text, self.flags) {
                Ok(query) => (Some(Arc::new(query)), None),
                Err(error) => (None, Some(error)),
            },
        };
    }

    /// Открывает поле замены и ставит в него фокус либо закрывает его.
    pub(super) fn toggle_replace(&mut self) {
        self.replacement_field = match self.replacement_field.take() {
            Some(_) => None,
            None => Some(Field::new("")),
        };
        self.replace_focused = self.replacement_field.is_some();
    }

    pub(super) fn toggle(&mut self, switch: SearchToggle) {
        let flag = match switch {
            SearchToggle::Case => &mut self.flags.case,
            SearchToggle::Word => &mut self.flags.word,
            SearchToggle::Regex => &mut self.flags.regex,
        };
        *flag = !*flag;
    }

    /// Какие переключатели включены, в порядке их кнопок.
    pub(super) fn switches(&self) -> [bool; 3] {
        switch_states(|switch| match switch {
            SearchToggle::Case => self.flags.case,
            SearchToggle::Word => self.flags.word,
            SearchToggle::Regex => self.flags.regex,
        })
    }

    /// Описание ошибки в регулярном выражении.
    pub(super) fn error_text(&self) -> Option<String> {
        let PatternError { at, problem } = self.pattern_error?;

        Some(Phrase::PatternError { at, problem }.to_string())
    }

    pub(super) fn is_preview_focused(&self) -> bool {
        matches!(&self.mode, SearchMode::Grep(grep) if grep.focused_preview.is_some())
    }
}

impl ComputeView<Prompt> for SearchLine {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PromptView {
        let InputView {
            caret, selection, ..
        } = self.field(self.focused_id()).input();
        let rows = match &self.mode {
            SearchMode::Grep(grep) => Some((&grep.list, grep.lines.len(), grep.version)),
            mode => mode.name_list(),
        };

        PromptView {
            kind: self.kind(),
            text: self.query_field.text().to_owned(),
            replacement: self
                .replacement_field
                .as_ref()
                .map(|field| field.text().to_owned()),
            replace_focused: self.replace_focused,
            switches: self.switches(),
            pattern_error: self.error_text(),
            caret,
            selection,
            rows: rows.map(|(list, count, version)| ResultsView {
                count,
                selected: list.selected(),
                top: list.top(),
                version,
            }),
            scope: match &self.mode {
                SearchMode::Grep(grep) => grep.scope.summary(),
                _ => String::new(),
            },
            focused_field: self.focused_id(),
        }
    }
}

impl ComputeView<Area> for SearchLine {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        let is_preview_focused = self.is_preview_focused();

        AreaView {
            cause: Some(self.cause.clone()),
            key_handling: Some(KeyHandling {
                context: if is_preview_focused {
                    Context::Peek
                } else {
                    Context::Prompt
                },
                accepts_text: !is_preview_focused,
                sees_unhandled: false,
            }),
            takes_focus: true,
            focused_child: match &self.mode {
                SearchMode::Grep(grep) => grep.focused_preview.clone(),
                _ => None,
            },
            actions: match self.mode {
                _ if is_preview_focused => PREVIEW_ACTIONS,
                SearchMode::Find(_) => FIND_ACTIONS,
                SearchMode::File(_) => FILE_ACTIONS,
                SearchMode::Grep(_) => GREP_ACTIONS,
                SearchMode::Symbol(_) => SYMBOL_ACTIONS,
                SearchMode::FileSymbol(_) => FILE_SYMBOL_ACTIONS,
            },
            no_repeat: match self.mode {
                SearchMode::Grep(_) => NO_REPEAT_ACTIONS,
                _ => &[],
            },
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: self.kind() != SearchKind::Find,
                above_backdrop: false,
            })
        }
    }
}

impl ComputeView<Place> for SearchLine {
    /// Поиск в тексте стоит в углу активной панели, окошки - над всем её текстом.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<PaneRects>(&());
        views.read::<ShownFiles>(&());
        let style = views.style();

        paint::line_rect(self, style, &views.views()).into()
    }
}
