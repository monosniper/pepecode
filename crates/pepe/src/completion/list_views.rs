//! Виды открытого списка дополнения: строки вариантов, область и место.

use super::*;

/// Строка варианта: буква и цвет вида, пояснение, совпавшие с набранным `typed` буквы.
fn row(item: &Candidate, typed: &str) -> Row {
    let (letter, class, _) = kind_of(item);
    let hint = if item.phrase { PHRASE } else { &item.hint };
    let marks = find(typed, &item.label).map(|found| found.letters());

    Row {
        label: item.label.clone(),
        hint: hint.to_owned(),
        letter,
        class,
        marks: marks.unwrap_or_default(),
    }
}

impl ComputeView<CompletionList> for OpenList {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> CompletionListView {
        let items = self.completing.items.iter();

        CompletionListView {
            path: self.completing.file.clone(),
            at: (self.completing.line, self.completing.start),
            rows: items.map(|item| row(item, &self.typed)).collect(),
            selected: self.list.selected(),
            top: self.list.top(),
            typed: self.typed.clone(),
            summary: self.summary.clone(),
        }
    }
}

impl ComputeView<Area> for OpenList {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Completion,
                accepts_text: false,
                sees_unhandled: true,
            }),
            actions: ACTS,
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: true,
                click_through: true,
            })
        }
    }
}

impl ComputeView<Place> for OpenList {
    /// У начала слова и сдвигается вместе с текстом.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let view = ComputeView::<CompletionList>::compute_view(self, &(), views);

        place_list(&self.anchor(), &view, views)
    }
}
