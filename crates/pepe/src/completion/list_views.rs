//! Публикует виды открытого списка дополнения: строки вариантов, область и место.

use super::*;

/// Строка списка для варианта `item`; `typed_text` - набранное, его буквы в подписи подсвечиваются.
fn row(item: &Candidate, typed_text: &str) -> Row {
    let (letter, class, _) = kind_of(item);
    let hint = if item.phrase { t(PHRASE) } else { &item.hint };
    let marks = find(typed_text, &item.label).map(|fuzzy_match| fuzzy_match.letters());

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
        let items = self.candidates.items.iter();

        CompletionListView {
            path: self.candidates.file.clone(),
            at: (self.candidates.line, self.candidates.start),
            rows: items.map(|item| row(item, &self.typed_text)).collect(),
            selected: self.list.selected(),
            top: self.list.top(),
            typed_text: self.typed_text.clone(),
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
            actions: ACTIONS,
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: true,
                click_through: true,
            })
        }
    }
}

impl ComputeView<Place> for OpenList {
    /// Список стоит у начала слова и прокручивается вместе с текстом.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let view = ComputeView::<CompletionList>::compute_view(self, &(), views);

        place_list(&self.anchor(), &view, views)
    }
}
