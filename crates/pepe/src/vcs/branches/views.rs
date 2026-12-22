//! Виды окошка веток: область и место.

use super::*;

impl ComputeView<Area> for Branches {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            cause: Some(self.cause.clone()),
            key_handling: Some(KeyHandling {
                context: Context::Prompt,
                accepts_text: true,
                sees_unhandled: false,
            }),
            takes_focus: true,
            actions: ACTS,
            ..AreaView::without_keys(AreaKind::InputLine {
                closes_on_outside_click: true,
                keeps_focus: false,
                above_backdrop: true,
            })
        }
    }
}

impl ComputeView<Place> for Branches {
    /// Под кнопкой ветки в заголовке.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        views.read::<Window>(&());
        views.read::<Project>(&());
        views.read::<BranchLabel>(&());
        views.place(&WINDOW_BACKGROUND);
        let style = views.style();
        let Some(board) = branches_anchor(&views.views()) else {
            return PlaceView::default();
        };
        let rect = with_measuring_pen(style, views.fonts(), |painter| {
            self.layout(painter, board).rect
        });

        Rect::new(
            f64::from(rect.left),
            f64::from(rect.top) + board.top as f64,
            f64::from(rect.width),
            rect.height as f64,
        )
        .into()
    }
}
