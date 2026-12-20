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
    view::{Islands, IslandsView, Shown, ShownView, Tabs, TabsView, text_area},
};
use crate::{
    exec::{
        Reader, View,
        view::{Area, AreaKind, AreaView, EDITOR, Place, PlaceView, Rect},
    },
    hints::view::Crumbs,
    layout::view::Rooms,
    preview::view::Aside,
    vcs::view::{Authors, authors_width},
};

impl View<Shown> for Sides {
    fn view(&self, (): &(), _: &mut Reader) -> ShownView {
        ShownView {
            shown: self.shown.clone(),
            right: self.right,
        }
    }
}

impl View<Tabs> for Sides {
    fn view(&self, (): &(), _: &mut Reader) -> TabsView {
        TabsView {
            rows: self.rows.clone(),
            tops: self.tops,
        }
    }
}

impl View<Islands> for Sides {
    fn view(&self, (): &(), seen: &mut Reader) -> IslandsView {
        let editor = seen.place(&EDITOR).map(|(_, place)| place.rect.area());
        let Some((editor, rooms)) = editor.zip(seen.see::<Rooms>(&())) else {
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
                .and_then(|it| seen.see::<Authors>(it));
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
        let aside = seen.see::<Aside>(&()).cloned().flatten();
        let place = aside.zip(islands[active]).map(|(aside, island)| {
            let (cut, place, gap) = layout::aside(island, aside.share, aside.apart, look.scale.ui);
            islands[active] = Some(cut);
            (place, gap)
        });
        // Полоса крошек показанного - внизу острова под текстом и колонкой авторов.
        for (side, island) in islands.iter_mut().enumerate() {
            let crumbs = self.shown[side]
                .as_ref()
                .and_then(|it| seen.see::<Crumbs>(it));
            if let (Some(island), Some(_)) = (island, crumbs) {
                let height = look.scale.size(CRUMBS).min(island.text.height);
                island.text.height -= height;
            }
        }

        IslandsView(islands, place)
    }
}

impl View<Area> for Sides {
    fn view(&self, (): &(), _: &mut Reader) -> AreaView {
        AreaView {
            active: self.active().cloned().map(text_area),
            ..AreaView::plain(AreaKind::Pane)
        }
    }
}

impl View<Place> for Tab {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> PlaceView {
        let is = |it: &Option<PathBuf>| it.as_ref() == Some(path);
        let side = (seen.see::<Shown>(&())).and_then(|shown| shown.shown.iter().position(is));
        let island = side
            .zip(seen.see::<Islands>(&()))
            .and_then(|(side, islands)| islands.0[side]);
        let text = island.map(|island| Rect::from(island.text));

        text.unwrap_or_default().into()
    }
}

impl View<Area> for Band {
    fn view(&self, _: &bool, _: &mut Reader) -> AreaView {
        AreaView::plain(AreaKind::Pane)
    }
}

impl View<Place> for Band {
    fn view(&self, right: &bool, seen: &mut Reader) -> PlaceView {
        let island = (seen.see::<Islands>(&())).and_then(|islands| islands.0[usize::from(*right)]);
        let tabs = island.map(|island| Rect::from(island.tabs));

        tabs.unwrap_or_default().into()
    }
}
