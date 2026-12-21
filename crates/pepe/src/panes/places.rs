//! Виды панелей: показанное, ряды вкладок, острова, места вкладок и полос.

use std::path::PathBuf;

use pepe_ui::{
    draw,
    draw::{layout, layout::Island, pen::CRUMBS},
};

use super::{
    Band, Tab,
    sides::Sides,
    strip::page,
    view::{IslandsView, PaneRects, ShownFiles, ShownView, Tabs, TabsView, text_area},
};
use crate::{
    exec::{
        ComputeView, TrackingReader,
        view::{Area, AreaKind, AreaView, EDITOR, Place, PlaceView, Rect},
    },
    hints::view::Breadcrumbs,
    layout::view::WindowLayout,
    preview::view::PreviewPane,
    vcs::view::{BlameColumn, authors_width},
};

impl ComputeView<ShownFiles> for Sides {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> ShownView {
        ShownView {
            shown: self.shown.clone(),
            right: self.right,
        }
    }
}

impl ComputeView<Tabs> for Sides {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> TabsView {
        TabsView {
            rows: self.rows.clone(),
            tops: self.tops,
        }
    }
}

impl ComputeView<PaneRects> for Sides {
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> IslandsView {
        let editor = seen.place(&EDITOR).map(|(_, place)| place.rect.area());
        let Some((editor, rooms)) = editor.zip(seen.read::<WindowLayout>(&())) else {
            return IslandsView::default();
        };
        let (look, fonts) = (seen.look(), seen.fonts());
        let island = |side: usize| {
            let column = rooms.columns[side];
            let area = draw::Area {
                left: column.left,
                width: column.width,
                ..editor
            };
            let rows = page(&self.rows[side], column.width, look, fonts);
            let mut island = Island::new(area, look.scale.ui, rows);
            // Колонка авторов строк показанного - слева от текста.
            let authors = self.shown[side]
                .as_ref()
                .and_then(|it| seen.read::<BlameColumn>(it));
            if let Some(authors) = authors {
                let width = authors_width(*authors, look.scale.ui, column.width);
                island.text.left += width;
                island.text.width -= width;
            }

            (side == 0 || column.width > 0).then_some(island)
        };
        let mut islands = [0, 1].map(island);
        // Предпросмотр справа от текста активной панели.
        let active = usize::from(self.right);
        let aside = seen.read::<PreviewPane>(&()).cloned().flatten();
        let place = aside.zip(islands[active]).map(|(aside, island)| {
            let (cut, place, gap) = layout::aside(island, aside.share, aside.apart, look.scale.ui);
            islands[active] = Some(cut);
            (place, gap)
        });
        // Полоса крошек показанного - внизу острова под текстом и колонкой авторов.
        for (side, island) in islands.iter_mut().enumerate() {
            let crumbs = self.shown[side]
                .as_ref()
                .and_then(|it| seen.read::<Breadcrumbs>(it));
            if let (Some(island), Some(_)) = (island, crumbs) {
                let height = look.scale.size(CRUMBS).min(island.text.height);
                island.text.height -= height;
            }
        }

        IslandsView(islands, place)
    }
}

impl ComputeView<Area> for Sides {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            focused_child: self.active().cloned().map(text_area),
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Place> for Tab {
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

impl ComputeView<Area> for Band {
    fn compute_view(&self, _: &bool, _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Pane)
    }
}

impl ComputeView<Place> for Band {
    fn compute_view(&self, right: &bool, seen: &mut TrackingReader) -> PlaceView {
        let island =
            (seen.read::<PaneRects>(&())).and_then(|islands| islands.0[usize::from(*right)]);
        let tabs = island.map(|island| Rect::from(island.tabs));

        tabs.unwrap_or_default().into()
    }
}
