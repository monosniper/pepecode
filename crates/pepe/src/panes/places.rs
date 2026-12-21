//! Виды панелей: показанное, ряды вкладок, прямоугольники панелей, места вкладок и полос.

use std::path::PathBuf;

use pepe_ui::{
    draw,
    draw::{layout, layout::PaneAreas, pen::BREADCRUMBS_HEIGHT},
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
            rows: self.rows.clone(),
            first_visible_rows: self.first_visible_rows,
        }
    }
}

impl ComputeView<PaneRects> for PanesState {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PaneRectsView {
        let editor = seen.place(&EDITOR).map(|(_, place)| place.rect.area());
        let Some((editor, rooms)) = editor.zip(seen.read::<WindowLayout>(&())) else {
            return PaneRectsView::default();
        };
        let (look, fonts) = (seen.look(), seen.fonts());
        let island = |side: usize| {
            let column = rooms.columns[side];
            let area = draw::Area {
                left: column.left,
                width: column.width,
                ..editor
            };
            let rows = row_count(&self.rows[side], column.width, look, fonts);
            let mut island = PaneAreas::new(area, look.scale.ui, rows);
            // Колонка авторов строк показанного - слева от текста.
            let authors = self.shown[side]
                .as_ref()
                .and_then(|it| seen.read::<BlameColumn>(it));
            if let Some(authors) = authors {
                let width = blame_column_width(*authors, look.scale.ui, column.width);
                island.text.left += width;
                island.text.width -= width;
            }

            (side == 0 || column.width > 0).then_some(island)
        };
        let mut islands = [0, 1].map(island);
        // Предпросмотр справа от текста активной панели.
        let active = usize::from(self.right_active);
        let aside = seen.read::<PreviewPane>(&()).cloned().flatten();
        let place = aside.zip(islands[active]).map(|(aside, island)| {
            let (cut, place, gap) =
                layout::with_preview(island, aside.share, aside.is_separate_pane, look.scale.ui);
            islands[active] = Some(cut);
            (place, gap)
        });
        // Полоса хлебных крошек показанного - внизу панели под текстом и колонкой авторов.
        for (side, island) in islands.iter_mut().enumerate() {
            let crumbs = self.shown[side]
                .as_ref()
                .and_then(|it| seen.read::<Breadcrumbs>(it));
            if let (Some(island), Some(_)) = (island, crumbs) {
                let height = look.scale.size(BREADCRUMBS_HEIGHT).min(island.text.height);
                island.text.height -= height;
            }
        }

        PaneRectsView(islands, place)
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
    fn compute_view(&self, path: &PathBuf, seen: &mut TrackingReader) -> PlaceView {
        let is = |it: &Option<PathBuf>| it.as_ref() == Some(path);
        let side = (seen.read::<ShownFiles>(&())).and_then(|shown| shown.shown.iter().position(is));
        let island = side
            .zip(seen.read::<PaneRects>(&()))
            .and_then(|(side, islands)| islands.0[side]);
        let text = island.map(|island| Rect::from(island.text));

        text.unwrap_or_default().into()
    }
}

impl ComputeView<Area> for TabBar {
    fn compute_view(&self, _: &bool, _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Pane)
    }
}

impl ComputeView<Place> for TabBar {
    fn compute_view(&self, right: &bool, seen: &mut TrackingReader) -> PlaceView {
        let island =
            (seen.read::<PaneRects>(&())).and_then(|islands| islands.0[usize::from(*right)]);
        let tabs = island.map(|island| Rect::from(island.tabs));

        tabs.unwrap_or_default().into()
    }
}
