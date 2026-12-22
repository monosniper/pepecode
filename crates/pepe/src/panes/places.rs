//! Виды панелей: что в них показано, порядок вкладок, прямоугольники панелей, полос и текстов.

use std::path::PathBuf;

use pepe_ui::{
    draw,
    draw::{layout, layout::PaneParts, parts::BREADCRUMBS_HEIGHT},
};

use super::{
    TabBar, TabState,
    state::PanesState,
    tab_bar_layout::row_count,
    view::{PaneRects, PaneRectsView, ShownFiles, ShownFilesView, Tabs, TabsView, text_area},
};
use crate::{
    exec::{
        ComputeView, TrackingReader,
        view::{Area, AreaKind, AreaView, EDITOR, Place, PlaceView, Rect},
    },
    hints::view::Breadcrumbs,
    layout::view::WindowLayout,
    preview::view::PreviewPane,
    vcs::view::{BlameColumn, blame_column_width},
};

impl ComputeView<ShownFiles> for PanesState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> ShownFilesView {
        ShownFilesView {
            shown: self.shown.clone(),
            right_active: self.right_active,
        }
    }
}

impl ComputeView<Tabs> for PanesState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> TabsView {
        TabsView {
            tabs: self.tabs.clone(),
            first_visible_rows: self.first_visible_rows,
        }
    }
}

impl ComputeView<PaneRects> for PanesState {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PaneRectsView {
        let editor_rect = views
            .place(&EDITOR)
            .map(|(_, preview_place)| preview_place.rect.area());
        let Some((editor_rect, window_layout)) = editor_rect.zip(views.read::<WindowLayout>(&()))
        else {
            return PaneRectsView::default();
        };
        let (style, fonts) = (views.style(), views.fonts());
        let make_pane = |side: usize| {
            let column = window_layout.columns[side];
            let rect = draw::PixelRect {
                left: column.left,
                width: column.width,
                ..editor_rect
            };
            let rows = row_count(&self.tabs[side], column.width, style, fonts);
            let mut parts = PaneParts::new(rect, style.scale.ui, rows);
            // Слева от текста - колонка авторов строк, если она включена.
            let blame_column = self.shown[side]
                .as_ref()
                .and_then(|it| views.read::<BlameColumn>(it));
            if let Some(blame_column) = blame_column {
                let width = blame_column_width(*blame_column, style.scale.ui, column.width);
                parts.text.left += width;
                parts.text.width -= width;
            }

            (side == 0 || column.width > 0).then_some(parts)
        };
        let mut panes = [0, 1].map(make_pane);
        // Предпросмотр берёт место справа от текста активной панели.
        let active_side = usize::from(self.right_active);
        let preview = views.read::<PreviewPane>(&()).cloned().flatten();
        let preview_place = preview.zip(panes[active_side]).map(|(preview, pane)| {
            let (text_pane, preview_place, gap) = layout::with_preview(
                pane,
                preview.share,
                preview.is_separate_pane,
                style.scale.ui,
            );
            panes[active_side] = Some(text_pane);
            (preview_place, gap)
        });
        // Полоса хлебных крошек стоит внизу панели, под текстом и колонкой авторов.
        for (side, pane) in panes.iter_mut().enumerate() {
            let breadcrumbs = self.shown[side]
                .as_ref()
                .and_then(|it| views.read::<Breadcrumbs>(it));
            if let (Some(pane), Some(_)) = (pane, breadcrumbs) {
                let height = style.scale.size(BREADCRUMBS_HEIGHT).min(pane.text.height);
                pane.text.height -= height;
            }
        }

        PaneRectsView(panes, preview_place)
    }
}

impl ComputeView<Area> for PanesState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            focused_child: self.active().cloned().map(text_area),
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Place> for TabState {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> PlaceView {
        let is_same_file = |it: &Option<PathBuf>| it.as_ref() == Some(path);
        let side = (views.read::<ShownFiles>(&()))
            .and_then(|shown| shown.shown.iter().position(is_same_file));
        let pane = side
            .zip(views.read::<PaneRects>(&()))
            .and_then(|(side, panes)| panes.0[side]);
        let text_rect = pane.map(|pane| Rect::from(pane.text));

        text_rect.unwrap_or_default().into()
    }
}

impl ComputeView<Area> for TabBar {
    fn compute_view(&self, _: &bool, _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Pane)
    }
}

impl ComputeView<Place> for TabBar {
    fn compute_view(&self, right: &bool, views: &mut TrackingReader) -> PlaceView {
        let pane = (views.read::<PaneRects>(&())).and_then(|panes| panes.0[usize::from(*right)]);
        let tabs_rect = pane.map(|pane| Rect::from(pane.tabs));

        tabs_rect.unwrap_or_default().into()
    }
}
