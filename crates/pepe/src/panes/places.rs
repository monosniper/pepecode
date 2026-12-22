//! Виды панелей: показанное, ряды вкладок, прямоугольники панелей, места вкладок и полос.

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
        let editor = views.place(&EDITOR).map(|(_, place)| place.rect.area());
        let Some((editor, rooms)) = editor.zip(views.read::<WindowLayout>(&())) else {
            return PaneRectsView::default();
        };
        let (style, fonts) = (views.style(), views.fonts());
        let pane = |side: usize| {
            let column = rooms.columns[side];
            let rect = draw::PixelRect {
                left: column.left,
                width: column.width,
                ..editor
            };
            let rows = row_count(&self.tabs[side], column.width, style, fonts);
            let mut pane = PaneParts::new(rect, style.scale.ui, rows);
            // Колонка авторов строк показанного - слева от текста.
            let authors = self.shown[side]
                .as_ref()
                .and_then(|it| views.read::<BlameColumn>(it));
            if let Some(authors) = authors {
                let width = blame_column_width(*authors, style.scale.ui, column.width);
                pane.text.left += width;
                pane.text.width -= width;
            }

            (side == 0 || column.width > 0).then_some(pane)
        };
        let mut panes = [0, 1].map(pane);
        // Предпросмотр справа от текста активной панели.
        let active = usize::from(self.right_active);
        let aside = views.read::<PreviewPane>(&()).cloned().flatten();
        let place = aside.zip(panes[active]).map(|(aside, pane)| {
            let (cut, place, gap) =
                layout::with_preview(pane, aside.share, aside.is_separate_pane, style.scale.ui);
            panes[active] = Some(cut);
            (place, gap)
        });
        // Полоса хлебных крошек показанного - внизу панели под текстом и колонкой авторов.
        for (side, pane) in panes.iter_mut().enumerate() {
            let crumbs = self.shown[side]
                .as_ref()
                .and_then(|it| views.read::<Breadcrumbs>(it));
            if let (Some(pane), Some(_)) = (pane, crumbs) {
                let height = style.scale.size(BREADCRUMBS_HEIGHT).min(pane.text.height);
                pane.text.height -= height;
            }
        }

        PaneRectsView(panes, place)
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
        let is = |it: &Option<PathBuf>| it.as_ref() == Some(path);
        let side =
            (views.read::<ShownFiles>(&())).and_then(|shown| shown.shown.iter().position(is));
        let pane = side
            .zip(views.read::<PaneRects>(&()))
            .and_then(|(side, panes)| panes.0[side]);
        let text = pane.map(|pane| Rect::from(pane.text));

        text.unwrap_or_default().into()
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
        let tabs = pane.map(|pane| Rect::from(pane.tabs));

        tabs.unwrap_or_default().into()
    }
}
