use std::{path::PathBuf, sync::Arc};

use pepe_ui::{
    draw::{
        UiStyle,
        parts::{PopupKind, PopupRow, PopupView, RowIcon},
    },
    syntax::HighlightKind,
};

use crate::{
    exec::{SinglePublisher, ViewType},
    popup::view::PopupContent,
};

/// Строка списка: `letter` - буква типа варианта, `class` - тип подсветки, чьим цветом она
/// нарисована, `marks` - буквы подписи, совпавшие с набранным.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    pub hint: String,
    pub letter: char,
    pub class: Option<HighlightKind>,
    pub marks: Vec<usize>,
}

/// Открытый список: `at` - начало набираемого слова, `top` - верх видимой части без плавной
/// прокрутки, `summary` - сколько вариантов каждого типа.
#[derive(Clone, Debug, PartialEq)]
pub struct CompletionListView {
    pub path: PathBuf,
    pub at: (usize, usize),
    pub rows: Arc<[Row]>,
    pub selected: usize,
    pub top: f64,
    pub typed_text: String,
    pub summary: String,
}

impl PopupContent for CompletionListView {
    fn with<R>(
        &self,
        (at, scroll_offset): ((f64, f64), f64),
        style: &UiStyle,
        callback: impl FnOnce(&PopupView) -> R,
    ) -> R {
        let theme = &style.theme;
        let rows: Vec<PopupRow> = (self.rows.iter())
            .map(|row| {
                let color = row
                    .class
                    .map_or(theme.dim, |class| theme.syntax[class.index()]);

                PopupRow {
                    text: &row.label,
                    sub: &row.hint,
                    is_tall: false,
                    key: "",
                    marks: (&row.marks, &[]),
                    icon: RowIcon::Kind(row.letter, color),
                    code: None,
                    forget: false,
                    disabled: false,
                }
            })
            .collect();

        callback(&PopupView {
            at,
            scroll_offset,
            rows: &rows,
            selected: self.selected,
            kind: PopupKind::Completion {
                summary: &self.summary,
            },
        })
    }
}

pub struct CompletionList;

impl ViewType for CompletionList {
    type Publisher = SinglePublisher<super::Completion>;
    type Id = ();
    type Value = CompletionListView;
}
