//! Места вида и предпросмотра вместо текста, слой открытия, место под указателем.

use std::path::{Path, PathBuf};

use pepe_lib::{
    editor::scroll::wheel_of,
    keymap::Gesture,
    viewers::{kind::ViewKind, preview},
};
use pepe_ui::draw::layout::SPACE;

use super::{Texts, open::Open, view::HoveredChar};
use crate::{
    exec::{
        ComponentId, ComputeView, Cx, TrackingReader,
        input::Context,
        view::{
            Area, AreaId, AreaKind, AreaRef, AreaView, EDITOR, KeyHandling, Place, PlaceView, Rect,
        },
    },
    panes::view::{PaneRects, text_area},
    preview::view::PreviewPane,
};

/// Место текста под указателем.
pub(super) struct Pointing(pub(super) (PathBuf, (usize, usize)));

/// Слой клавиш, пока файл открывается.
pub(super) struct Waits;

/// Вид вкладки не текста стоит на месте текста.
pub(super) struct Cover;

impl ComputeView<Place> for Cover {
    fn compute_view(&self, path: &PathBuf, seen: &mut TrackingReader) -> PlaceView {
        let place = seen.place(&text_area(path.clone()));

        place.map_or(PlaceView::default(), |(_, place)| place.rect.into())
    }
}

/// Предпросмотр справа от текста: место его даёт текст, пока предпросмотр стоит у него.
pub(super) struct Side;

impl ComputeView<Place> for Side {
    /// Место предпросмотра с его границей: от заголовка окна до строки статуса, у Markdown - ещё
    /// половина зазора над текстом.
    fn compute_view(&self, path: &PathBuf, seen: &mut TrackingReader) -> PlaceView {
        let aside = seen.read::<PreviewPane>(&()).cloned().flatten();
        let place = (seen.read::<PaneRects>(&()))
            .and_then(|islands| islands.1)
            .filter(|_| aside.is_some_and(|aside| aside.path == *path));
        let (Some((area, gap)), Some((_, editor))) = (place, seen.place(&EDITOR)) else {
            return PlaceView::default();
        };
        let (rect, editor) = (Rect::from(area), editor.rect);
        let half = match gap {
            0 => f64::from(SPACE * seen.look().scale.ui) / 2.0,
            _ => 0.0,
        };
        let width = rect.width + half;

        Rect::new(rect.x - half, editor.y, width, editor.height).into()
    }
}

impl Texts {
    /// Вид вместо текста `path` - у не текста, место предпросмотра - у текста с ним.
    pub(super) fn cover(&mut self, path: &Path, cx: &mut Cx<Self>) {
        if !ViewKind::of(path).edits_text() {
            self.covers.insert(path.to_owned(), Cover, cx);
        } else if preview::has(path) {
            self.sides.insert(path.to_owned(), Side, cx);
        }
    }

    /// Текст `path` закрыт или переехал: места вида и предпросмотра у него нет.
    pub(super) fn uncover(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        self.covers.remove(path, cx);
        self.sides.remove(path, cx);
    }

    /// Клавиши - тексту, а не его предпросмотру; `path` - только у этого текста, иначе у всех.
    pub(super) fn unside(&mut self, path: Option<&PathBuf>, cx: &mut Cx<Self>) {
        let aside = |(it, open): (&PathBuf, &Open)| {
            (open.aside && path.is_none_or(|path| path == it)).then(|| it.clone())
        };
        let paths: Vec<PathBuf> = self.open.iter().filter_map(aside).collect();
        for path in paths {
            if let Some(open) = self.open.get_mut(&path, cx) {
                open.aside = false;
            }
        }
    }

    /// Колесо над текстом `path` или его предпросмотром: прокрутка, с Ctrl - размер кода.
    pub(super) fn wheel(&mut self, path: &PathBuf, (delta, phase): Wheel, cx: &mut Cx<Self>) {
        if cx.views().modifiers_held(Gesture::CodeSize.mods()) {
            let line = cx.look().line() as f64;
            return Self::zoom(self.zoom.wheel(wheel_of(delta, phase, line)), cx);
        }
        let place = Self::place(path, cx);
        let Some((open, place)) = self.open.get_mut(path, cx).zip(place) else {
            return;
        };
        open.wheel((delta, phase), place, &cx.views(), cx.now);
        self.stop(Some(path), cx);
    }
}

pub(super) type Wheel = (winit::event::MouseScrollDelta, winit::event::TouchPhase);

impl ComputeView<HoveredChar> for Pointing {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> (PathBuf, (usize, usize)) {
        self.0.clone()
    }
}

pub(super) const OPENING: AreaRef = AreaRef {
    component: ComponentId::Texts,
    area: AreaId::Opening,
};

impl ComputeView<Area> for Waits {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> AreaView {
        let (dismiss, passes) = (false, true);

        AreaView {
            key_handling: Some(KeyHandling {
                context: Context::Opening,
                accepts_text: false,
                sees_unhandled: false,
            }),
            ..AreaView::without_keys(AreaKind::Overlay {
                closes_on_outside_click: dismiss,
                click_through: passes,
            })
        }
    }
}

impl ComputeView<Place> for Waits {
    /// Над редактором; указателя не берёт.
    fn compute_view(&self, (): &(), seen: &mut TrackingReader) -> PlaceView {
        let editor = seen.place(&EDITOR);

        editor.map_or(PlaceView::default(), |(_, place)| place.rect.into())
    }
}
