//! Виды панелей: что в них показано, порядок вкладок, прямоугольники панелей, полос и текстов.

use super::view::{current_text, text_of_place};
use crate::exec::view::Project;
use crate::status::view::StatusParts;
use pepe_lib::{
    files::untitled::untitled_number, infra::util::relative, viewers::markdown_page::is_own_page,
};
use pepe_ui::draw::parts::{StatusPart, StatusSlot};
use pepe_ui::text::Phrase;
use std::path::PathBuf;

use pepe_lib::editor::split_tree::{PaneId, PanePlaces};
use pepe_ui::draw::{layout, layout::PaneParts, parts::BREADCRUMBS_HEIGHT};

use super::{
    TabBar, TabState,
    state::PanesState,
    tab_bar_layout::row_count,
    view::{
        PaneRects, PaneRectsView, ShownFiles, ShownFilesView, SplitLayout, Tabs, TabsView,
        max_tab_rows, pane_limits, text_area,
    },
};
use crate::{
    changes::view::{InlineHeader, header_height},
    exec::{
        ComputeView, TrackingReader,
        view::{Area, AreaKind, AreaView, EDITOR, Place, PlaceView, Rect},
    },
    hints::view::Breadcrumbs,
    preview::view::PreviewPane,
    vcs::view::{BlameColumn, blame_column_width},
};

impl ComputeView<StatusParts> for PanesState {
    /// Путь показанного файла от корня проекта; у безымянного текста - его название.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> Vec<StatusPart> {
        views.read::<ShownFiles>(&());
        // Место предпросмотра поиска говорит, показан ли его текст поверх вкладок.
        let places: Vec<_> = views.ids::<Place>().collect();
        for place in places
            .into_iter()
            .filter(|place| text_of_place(place).is_some())
        {
            views.read::<Place>(place);
        }
        let Some(file) = current_text(&views.views()) else {
            return Vec::new();
        };
        let path = match untitled_number(file) {
            // Где лежит страница, пользователю неважно: её пишет сам редактор.
            _ if is_own_page(file) => return Vec::new(),
            Some(number) => Phrase::Untitled(number),
            None => {
                let root = views.read::<Project>(&());
                let path = root.map_or(&**file, |root| relative(file, root));
                let names: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();

                Phrase::ShownPath(names.join(" / ").into())
            }
        };

        vec![StatusPart::new(StatusSlot::Path, path)]
    }
}

impl ComputeView<ShownFiles> for PanesState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> ShownFilesView {
        let panes = self.panes.iter();

        ShownFilesView {
            panes: panes
                .map(|pane| (pane.id, pane.shown_path.clone()))
                .collect(),
            active_pane: self.active,
        }
    }
}

impl ComputeView<Tabs> for PanesState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> TabsView {
        TabsView {
            panes: self.panes.clone(),
            splits: self.splits.clone(),
        }
    }
}

impl ComputeView<SplitLayout> for PanesState {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PanePlaces {
        let editor_place = views.place(&EDITOR).map(|(_, place)| place.rect.area());
        let limits = pane_limits(views.style().scale);

        editor_place.map_or_else(PanePlaces::default, |rect| {
            self.splits.places(rect, limits, self.active)
        })
    }
}

impl ComputeView<PaneRects> for PanesState {
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PaneRectsView {
        let Some(places) = views.read::<SplitLayout>(&()) else {
            return PaneRectsView::default();
        };
        let (style, fonts) = (views.style(), views.fonts());
        let preview_pane = views.read::<PreviewPane>(&()).cloned().flatten();
        let mut preview = None;
        let mut panes = Vec::new();
        for (pane, &(id, rect)) in self.panes.iter().zip(&places.panes) {
            let rows = row_count(&pane.tabs, rect.width, style, fonts)
                .min(max_tab_rows(rect, style.scale));
            let mut parts = PaneParts::new(rect, style.scale.ui, rows);
            let shown_path = pane.shown_path.as_ref();
            // Слева от текста - колонка авторов строк, если она включена.
            if let Some(blame_column) = shown_path.and_then(|it| views.read::<BlameColumn>(it)) {
                let width = blame_column_width(*blame_column, style.scale.ui, rect.width);
                parts.text.left += width;
                parts.text.width -= width;
            }
            // У файла запроса на слияние над текстом стоит шапка сравнения.
            if shown_path
                .and_then(|it| views.read::<InlineHeader>(it))
                .is_some()
            {
                let height = header_height(style).min(parts.text.height);
                parts.text.top += height;
                parts.text.height -= height;
            }
            // Предпросмотр берёт место справа от текста активной панели. Тексту и ему остаётся не
            // меньше наименьшей ширины панели, а где на двоих места нет, предпросмотра нет.
            let min_width = pane_limits(style.scale).min_width as f32;
            let text_width = parts.text.width as f32;
            let min_share = min_width / text_width.max(1.0);
            if let Some(preview_pane) = preview_pane
                .as_ref()
                .filter(|_| id == self.active && min_share <= 0.5)
            {
                let (text_pane, preview_place, gap) = layout::with_preview(
                    parts,
                    preview_pane.share.clamp(min_share, 1.0 - min_share),
                    preview_pane.is_separate_pane,
                    style.scale.ui,
                );
                parts = text_pane;
                preview = Some((preview_place, gap));
            }
            // Полоса хлебных крошек стоит внизу панели, под текстом и колонкой авторов.
            if shown_path
                .and_then(|it| views.read::<Breadcrumbs>(it))
                .is_some()
            {
                let height = style.scale.size(BREADCRUMBS_HEIGHT).min(parts.text.height);
                parts.text.height -= height;
            }
            panes.push((id, parts));
        }

        PaneRectsView { panes, preview }
    }
}

impl ComputeView<Area> for PanesState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            focused_child: self.shown_path().cloned().map(text_area),
            ..AreaView::without_keys(AreaKind::Pane)
        }
    }
}

impl ComputeView<Place> for TabState {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> PlaceView {
        let id = views
            .read::<ShownFiles>(&())
            .and_then(|shown_files| shown_files.pane_of(path));
        let pane = id
            .zip(views.read::<PaneRects>(&()))
            .and_then(|(id, panes)| panes.pane(id));
        let text_rect = pane.map(|pane| Rect::from(pane.text));

        text_rect.unwrap_or_default().into()
    }
}

impl ComputeView<Area> for TabBar {
    fn compute_view(&self, _: &PaneId, _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Pane)
    }
}

impl ComputeView<Place> for TabBar {
    fn compute_view(&self, id: &PaneId, views: &mut TrackingReader) -> PlaceView {
        let pane = (views.read::<PaneRects>(&())).and_then(|panes| panes.pane(*id));
        let tabs_rect = pane.map(|pane| Rect::from(pane.tabs));

        tabs_rect.unwrap_or_default().into()
    }
}
