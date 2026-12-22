//! Открытая строка: поля, переключатели, искомое и то, что под ней; её виды.

use std::sync::Arc;

use pepe_core::{PatternError, Query, SearchFlags};
use pepe_ui::{
    draw::{InputView, buttons::SearchToggle},
    text::Phrase,
};

use super::{
    TextSearch,
    files::FileSearch,
    grep::ProjectSearch,
    paint,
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
    },
};

pub(super) struct SearchLine {
    /// Которая это строка с начала работы: прочитанное из буфера - той, что просила.
    pub(super) number: u64,
    cause: OpenCause,
    pub(super) query_field: Field,
    /// Поле замены, если открыто.
    pub(super) replacement_field: Option<Field>,
    /// Клавиши строки - у поля замены.
    pub(super) replace_focused: bool,
    pub(super) flags: SearchFlags,
    /// Искомое; `None` - искать нечего.
    pub(super) query: Option<Arc<Query>>,
    pub(super) pattern_error: Option<PatternError>,
    pub(super) mode: SearchMode,
}

/// Что ищет строка и что под ней.
pub(super) enum SearchMode {
    Find(TextSearch),
    File(FileSearch),
    Grep(Box<ProjectSearch>),
}

/// Действия обеих строк с переключателями и полем замены, кроме действий поля.
const SWITCHES: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::FindSelectFound,
    KeyAction::FocusNext,
    KeyAction::FocusPrev,
    KeyAction::FindCase,
    KeyAction::FindWord,
    KeyAction::FindRegex,
];
const FIND: &[KeyAction] = &[
    KeyAction::FindInFile,
    KeyAction::ReplaceInFile,
    KeyAction::FindNext,
    KeyAction::FindPrev,
];
const PAGES: &[KeyAction] = &[KeyAction::ListPageUp, KeyAction::ListPageDown];
const GREP: &[KeyAction] = &[KeyAction::FindProject, KeyAction::ReplaceProject];
const FILE: &[KeyAction] = &[
    KeyAction::CommonCancel,
    KeyAction::FindFile,
    KeyAction::ListUp,
    KeyAction::ListDown,
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::FindSelectFound,
];
const FIND_ACTS: &[KeyAction] = &concat_actions::<
    { FIND.len() + SWITCHES.len() + field::ACTS.len() },
>(&[FIND, SWITCHES, field::ACTS]);
const GREP_ACTS: &[KeyAction] = &concat_actions::<
    { GREP.len() + PAGES.len() + SWITCHES.len() + field::ACTS.len() },
>(&[GREP, PAGES, SWITCHES, field::ACTS]);
const FILE_ACTS: &[KeyAction] =
    &concat_actions::<{ FILE.len() + PAGES.len() + field::ACTS.len() }>(&[
        FILE,
        PAGES,
        field::ACTS,
    ]);

/// Действия строки, пока клавиши у предпросмотра.
const PREVIEW_ACTS: &[KeyAction] = &[KeyAction::CommonCancel];

/// Выбор найденного по проекту: удержание Enter его не повторяет.
const NO_REPEAT_ACTS: &[KeyAction] = &[
    KeyAction::ListAccept,
    KeyAction::ListOpenAside,
    KeyAction::FindSelectFound,
];

/// Какие действия раскладки берёт хоть одна строка.
#[cfg(test)]
pub(crate) const ACTS: [&[KeyAction]; 3] = [FIND_ACTS, GREP_ACTS, FILE_ACTS];

impl SearchLine {
    pub(super) fn new(
        (number, cause): (u64, OpenCause),
        text: String,
        with: Option<String>,
        flags: SearchFlags,
        mode: SearchMode,
    ) -> Self {
        SearchLine {
            number,
            cause,
            query_field: Field::new(text),
            // Клавиши - пустому полю замены.
            replace_focused: with.as_ref().is_some_and(String::is_empty),
            replacement_field: with.map(Field::new),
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
        }
    }

    /// Поле поиска или замены (`id` 1).
    pub(super) fn field(&mut self, id: usize) -> &mut Field {
        match (id, &mut self.replacement_field) {
            (1, Some(with)) => with,
            _ => &mut self.query_field,
        }
    }

    /// Поле, у которого клавиши.
    pub(super) fn focused_field(&mut self) -> &mut Field {
        self.field(usize::from(self.replace_focused))
    }

    /// Искомое - по набранному и переключателям.
    pub(super) fn update_query(&mut self) {
        (self.query, self.pattern_error) = match self.query_field.text() {
            "" => (None, None),
            text => match Query::new(text, self.flags) {
                Ok(query) => (Some(Arc::new(query)), None),
                Err(bad) => (None, Some(bad)),
            },
        };
    }

    /// Поле замены открыто, клавиши ему, или закрыто.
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

    pub(super) fn switches(&self) -> [bool; 3] {
        [self.flags.case, self.flags.word, self.flags.regex]
    }

    /// Ошибка в выражении словами.
    pub(super) fn error_text(&self) -> Option<String> {
        let PatternError { at, problem } = self.pattern_error?;

        Some(Phrase::PatternError { at, problem }.to_string())
    }

    /// Клавиши у предпросмотра.
    pub(super) fn is_preview_focused(&self) -> bool {
        matches!(&self.mode, SearchMode::Grep(grep) if grep.focused_preview.is_some())
    }
}

impl ComputeView<Prompt> for SearchLine {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> PromptView {
        let typing = match &self.replacement_field {
            Some(with) if self.replace_focused => with,
            _ => &self.query_field,
        };
        let InputView {
            caret, selection, ..
        } = typing.input();
        let rows = match &self.mode {
            SearchMode::Find(_) => None,
            SearchMode::File(files) => Some((files.rows.len(), &files.list, files.version)),
            SearchMode::Grep(grep) => Some((grep.lines.len(), &grep.list, grep.version)),
        };

        PromptView {
            kind: self.kind(),
            text: self.query_field.text().to_owned(),
            replacement: self
                .replacement_field
                .as_ref()
                .map(|with| with.text().to_owned()),
            replace_focused: self.replace_focused,
            switches: self.switches(),
            pattern_error: self.error_text(),
            caret,
            selection,
            rows: rows.map(|(count, list, version)| ResultsView {
                count,
                selected: list.selected(),
                top: list.top(),
                version,
            }),
        }
    }
}

impl ComputeView<Area> for SearchLine {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        let peeking = self.is_preview_focused();

        AreaView {
            cause: Some(self.cause.clone()),
            key_handling: Some(KeyHandling {
                context: if peeking {
                    Context::Peek
                } else {
                    Context::Prompt
                },
                accepts_text: !peeking,
                sees_unhandled: false,
            }),
            takes_focus: true,
            focused_child: match &self.mode {
                SearchMode::Grep(grep) => grep.focused_preview.clone(),
                _ => None,
            },
            actions: match self.mode {
                _ if peeking => PREVIEW_ACTS,
                SearchMode::Find(_) => FIND_ACTS,
                SearchMode::File(_) => FILE_ACTS,
                SearchMode::Grep(_) => GREP_ACTS,
            },
            no_repeat: match self.mode {
                SearchMode::Grep(_) => NO_REPEAT_ACTS,
                _ => &[],
            },
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: self.kind() != SearchKind::Find,
                keeps_focus: false,
                above_backdrop: false,
            })
        }
    }
}

impl ComputeView<Place> for SearchLine {
    /// Поиск в тексте - в углу текста активной панели, окошки - над всем её текстом.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<PaneRects>(&());
        views.read::<ShownFiles>(&());
        let style = views.style();

        paint::line_rect(self, style, &views.views()).into()
    }
}
