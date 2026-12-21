use std::{path::PathBuf, sync::Arc};

use pepe_ui::{
    draw::{
        Look,
        pen::{PopRow, PopupKind, PopupView, Sign},
    },
    syntax::Class,
};

use crate::{
    exec::{SinglePublisher, ViewType},
    popup::view::PopupContent,
};

/// Строка списка: подпись, пояснение, буква вида и вид подсветки её цвета, совпавшие с набранным
/// буквы подписи.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    pub hint: String,
    pub letter: char,
    pub class: Option<Class>,
    pub marks: Vec<usize>,
}

/// Открытый список: файл и начало набираемого слова, строки, выбор, верх видимого без доезда,
/// набранное и сводка вариантов по видам.
#[derive(Clone, Debug, PartialEq)]
pub struct CompletionListView {
    pub path: PathBuf,
    pub at: (usize, usize),
    pub rows: Arc<[Row]>,
    pub picked: usize,
    pub top: f64,
    pub typed: String,
    pub summary: String,
}

impl PopupContent for CompletionListView {
    fn with<R>(
        &self,
        (at, scrolled): ((f64, f64), f64),
        look: &Look,
        using: impl FnOnce(&PopupView) -> R,
    ) -> R {
        let theme = &look.theme;
        let rows: Vec<PopRow> = (self.rows.iter())
            .map(|row| {
                let color = row
                    .class
                    .map_or(theme.dim, |class| theme.syntax[class.index()]);

                PopRow {
                    text: &row.label,
                    sub: &row.hint,
                    key: "",
                    marks: (&row.marks, &[]),
                    sign: Sign::Kind(row.letter, color),
                    code: None,
                    forget: false,
                    off: false,
                }
            })
            .collect();

        using(&PopupView {
            at,
            scrolled,
            rows: &rows,
            picked: self.picked,
            look: PopupKind::Completion {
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
