//! Места, которые тексты отдают показу файла и предпросмотру, слой открытия и символ под
//! указателем.

use std::path::{Path, PathBuf};

use pepe_lib::{
    editor::scroll::wheel_of,
    keymap::Gesture,
    viewers::{kind::ContentKind, preview},
};
use pepe_ui::draw::layout::SPACE;

use super::{Texts, open::OpenText, view::HoveredChar};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader,
        input::Context,
        view::{
            Area, AreaId, AreaKey, AreaKind, AreaView, EDITOR, KeyHandling, Place, PlaceView, Rect,
        },
    },
    panes::view::{PaneRects, pane_rect, text_area},
    preview::view::PreviewPane,
};

/// Символ текста под указателем.
pub(super) struct HoveredCharState(pub(super) (PathBuf, (usize, usize)));

/// Слой, который принимает клавиши, пока файл открывается.
pub(super) struct OpeningLayer;

/// Место для показа файла, который открыт не как текст: оно совпадает с местом текста.
pub(super) struct ViewerPlace;

impl ComputeView<Place> for ViewerPlace {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> PlaceView {
        let place = views.place(&text_area(path.clone()));

        place.map_or(PlaceView::default(), |(_, place)| place.rect.into())
    }
}

/// То же место для вкладки git.
pub(super) struct DiffPlace;

impl ComputeView<Place> for DiffPlace {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> PlaceView {
        ComputeView::<Place>::compute_view(&ViewerPlace, path, views)
    }
}

/// Место для предпросмотра справа от текста.
pub(super) struct PreviewPlace;

impl ComputeView<Place> for PreviewPlace {
    /// Место предпросмотра вместе с его границей: по высоте - вся панель редактора,
    /// у Markdown слева добавлена половина зазора между панелями. Пока предпросмотр показывает
    /// другой файл, место пустое.
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> PlaceView {
        let preview_pane = views.read::<PreviewPane>(&()).cloned().flatten();
        let place = (views.read::<PaneRects>(&()))
            .and_then(|pane_rects| pane_rects.preview)
            .filter(|_| preview_pane.is_some_and(|preview_pane| preview_pane.path == *path));
        let (Some((area, gap)), Some(pane)) = (place, pane_rect(path, views)) else {
            return PlaceView::default();
        };
        let (rect, pane) = (Rect::from(area), Rect::from(pane));
        let half_gap = match gap {
            0 => f64::from(SPACE * views.style().scale.ui) / 2.0,
            _ => 0.0,
        };
        let width = rect.width + half_gap;

        Rect::new(rect.x - half_gap, pane.y, width, pane.height).into()
    }
}

impl Texts {
    /// Публикует место для показа файла, который открыт не как текст, или место предпросмотра, если
    /// он у файла есть.
    pub(super) fn add_places(&mut self, path: &Path, cx: &mut Cx<Self>) {
        let open_text = self.open_texts.get(&path.to_owned());
        let kind = open_text.map_or_else(
            || ContentKind::of(path),
            |open_text| open_text.content_kind(path),
        );
        if kind == ContentKind::GitPage {
            self.diff_places.insert(path.to_owned(), DiffPlace, cx);
        } else if !kind.edits_text() {
            self.viewer_places.insert(path.to_owned(), ViewerPlace, cx);
        } else if preview::has(path) {
            self.preview_places
                .insert(path.to_owned(), PreviewPlace, cx);
        }
    }

    /// Убирает места показа и предпросмотра: текст `path` закрыт или переехал.
    pub(super) fn remove_places(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        self.viewer_places.remove(path, cx);
        self.diff_places.remove(path, cx);
        self.preview_places.remove(path, cx);
    }

    /// Возвращает клавиши от предпросмотра тексту `path`; `None` - всем текстам.
    pub(super) fn focus_text(&mut self, path: Option<&PathBuf>, cx: &mut Cx<Self>) {
        let preview_path = |(open_path, open_text): (&PathBuf, &OpenText)| {
            (open_text.preview_focused && path.is_none_or(|path| path == open_path))
                .then(|| open_path.clone())
        };
        let paths: Vec<PathBuf> = self.open_texts.iter().filter_map(preview_path).collect();
        for path in paths {
            if let Some(open_text) = self.open_texts.get_mut(&path, cx) {
                open_text.preview_focused = false;
            }
        }
    }

    /// Колесо над текстом `path` или его предпросмотром прокручивает текст, а с Ctrl меняет размер
    /// кода.
    pub(super) fn wheel(&mut self, path: &PathBuf, (delta, phase): WheelEvent, cx: &mut Cx<Self>) {
        if cx.views().are_modifiers_held(Gesture::CodeSize.mods()) {
            let line_height = cx.style().line() as f64;
            return Self::zoom(self.zoom.wheel(wheel_of(delta, phase, line_height)), cx);
        }
        let rect = Self::text_rect(path, cx);
        let Some((open_text, rect)) = self.open_texts.get_mut(path, cx).zip(rect) else {
            return;
        };
        open_text.wheel((delta, phase), rect, &cx.views(), cx.now);
        self.stop_animations(Some(path), cx);
    }
}

pub(super) type WheelEvent = (winit::event::MouseScrollDelta, winit::event::TouchPhase);

impl ComputeView<HoveredChar> for HoveredCharState {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> (PathBuf, (usize, usize)) {
        self.0.clone()
    }
}

pub(super) const OPENING: AreaKey = AreaKey {
    component: ComponentId::Texts,
    area: AreaId::Opening,
};

impl ComputeView<Area> for OpeningLayer {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Opening,
                accepts_text: false,
                sees_unhandled: false,
            }),
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: false,
                click_through: true,
            })
        }
    }
}

impl ComputeView<Place> for OpeningLayer {
    /// Слой лежит над редактором, но указатель пропускает.
    fn compute_view(&self, (): &(), views: &mut TrackingReader) -> PlaceView {
        let editor = views.place(&EDITOR);

        editor.map_or(PlaceView::default(), |(_, place)| place.rect.into())
    }
}
