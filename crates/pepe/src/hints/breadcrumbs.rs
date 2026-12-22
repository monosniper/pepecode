//! Хлебные крошки внизу панели под текстом: путь к курсору по структуре файла от сервера;
//! щелчок по части - курсор в её начало.

use std::path::PathBuf;

use pepe_lib::hints::breadcrumbs::{Symbol, enclosing_symbols};
use pepe_ui::draw::{
    DrawList, UiStyle,
    parts::{BREADCRUMBS_HEIGHT, Painter, crumb_rects},
};

use super::{Hints, view::Breadcrumbs};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        input::{CursorIcon, HitInfo, HitSpot},
        view::{Area, AreaId, AreaKey, AreaKind, AreaView, Place, PlaceView, Point, Rect},
    },
    panes::view::{ShownFiles, text_area},
    search::view::{Prompt, SearchKind},
    servers::view::{LanguageServer, Outline, OutlineView},
    texts::{
        msg::{JumpCause, JumpTarget, TextsMsg},
        view::{Caret, CaretView, Text, TextView},
    },
};

/// Полоса хлебных крошек показанного текста.
pub(super) struct BreadcrumbsBar;

pub(super) fn bar_area(path: PathBuf) -> AreaKey {
    AreaKey {
        component: crate::exec::ComponentId::Hints,
        area: AreaId::Breadcrumbs(path),
    }
}

/// Части структуры файла `outline`, в которых стоит курсор `caret` открытого текста, от внешней.
fn breadcrumb_symbols(
    (text, caret, outline): (Option<&TextView>, Option<&CaretView>, Option<&OutlineView>),
) -> Vec<Symbol> {
    let (Some(_), Some(caret), Some(outline)) = (text, caret, outline) else {
        return Vec::new();
    };

    enclosing_symbols(&outline.found, caret.position)
        .into_iter()
        .cloned()
        .collect()
}

impl ComputeView<Breadcrumbs> for BreadcrumbsBar {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> Vec<String> {
        let read = (
            views.read::<Text>(path),
            views.read::<Caret>(path),
            views.read::<Outline>(path),
        );

        breadcrumb_symbols(read)
            .into_iter()
            .map(|symbol| symbol.name)
            .collect()
    }
}

impl ComputeView<Area> for BreadcrumbsBar {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> AreaView {
        AreaView::without_keys(AreaKind::Pane)
    }
}

impl ComputeView<Place> for BreadcrumbsBar {
    /// Под текстом и колонкой авторов, которые `Panes` для неё поднял.
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> PlaceView {
        let Some((_, text)) = views.place(&text_area(path.clone())) else {
            return PlaceView::default();
        };
        let text = text.rect;
        let blame = AreaKey {
            component: crate::exec::ComponentId::Vcs,
            area: AreaId::Blame(path.clone()),
        };
        let blame = views.place(&blame).map(|(_, place)| place.rect.x);
        let left = blame.map_or(text.x, |left| left.min(text.x));
        let height = views.style().scale.size(BREADCRUMBS_HEIGHT) as f64;

        Rect::new(
            left,
            text.y + text.height,
            text.x + text.width - left,
            height,
        )
        .into()
    }
}

/// У текста `path` хлебные крошки: поддержан, язык включён и в пределе, готовый сервер языка
/// отдаёт структуру файла.
fn has_breadcrumbs(path: &PathBuf, views: &ViewReader) -> bool {
    let Some(text) = views.read::<Text>(path).filter(|text| text.supported) else {
        return false;
    };
    let module = text.parsed_as().map(|language| language.module());

    module.is_some_and(|module| {
        views
            .read::<LanguageServer>(&module)
            .is_some_and(|it| it.symbols)
    })
}

impl Hints {
    /// Полосы показанных текстов с хлебными крошками; под окошком поиска по проекту у активной
    /// панели её нет.
    pub(super) fn update_bars(&mut self, cx: &mut Cx<Self>) {
        let views = cx.views();
        let grepping = views
            .read::<Prompt>(&())
            .is_some_and(|it| it.kind == SearchKind::Grep);
        let wanted: Vec<PathBuf> = views.read::<ShownFiles>(&()).map_or(Vec::new(), |shown| {
            let active = usize::from(shown.right_active);
            let sides = shown.shown.iter().enumerate();
            let sides = sides.filter(|(side, _)| !(grepping && *side == active));

            (sides.filter_map(|(_, path)| path.clone()))
                .filter(|path| has_breadcrumbs(path, &views))
                .collect()
        });
        for path in self.breadcrumbs.ids() {
            if !wanted.contains(&path) {
                self.breadcrumbs.remove(&path, cx);
            }
        }
        for path in wanted {
            if self.breadcrumbs.get(&path).is_none() {
                self.breadcrumbs.insert(path, BreadcrumbsBar, cx);
            }
        }
    }

    /// Нажата часть `index` хлебных крошек текста `path`: курсор - в её начало с записью в историю.
    pub(super) fn open_breadcrumb(path: &PathBuf, index: usize, cx: &mut Cx<Self>) {
        let views = cx.views();
        let read = (
            views.read::<Text>(path),
            views.read::<Caret>(path),
            views.read::<Outline>(path),
        );
        let Some(start) = breadcrumb_symbols(read).get(index).map(|it| it.start) else {
            return;
        };
        let at = JumpTarget {
            at: start,
            end: None,
            center: true,
            utf16: false,
        };
        let (path, cause) = (path.clone(), JumpCause::Jump);
        cx.send(TextsMsg::MoveCaret { path, at, cause });
    }

    /// Над частью хлебных крошек - её номер.
    pub(super) fn breadcrumb_under(path: &PathBuf, at: Point, views: &ViewReader) -> HitInfo {
        let Some((_, place)) = views.place(&bar_area(path.clone())) else {
            return HitInfo::default();
        };
        let rect = place.rect;
        let parts = views.read::<Breadcrumbs>(path).cloned().unwrap_or_default();
        let spots = crumb_rects(
            (views.style(), views.fonts()),
            (rect.width as f32, rect.height as usize),
            &parts,
        );
        let (x, y) = ((at.x - rect.x) as f32, (at.y - rect.y) as i32);
        let hit = spots.iter().position(|spot| {
            (spot.left..spot.right()).contains(&x)
                && (spot.top..spot.top + spot.height as i32).contains(&y)
        });

        match hit {
            Some(index) => HitInfo {
                spot: HitSpot::Row(index),
                cursor_icon: CursorIcon::Pointer,
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        }
    }

    pub(super) fn paint_breadcrumbs(
        path: &PathBuf,
        rect: Rect,
        (style, views): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let parts = views.read::<Breadcrumbs>(path).cloned().unwrap_or_default();
        let hovered = match views.hovered_spot(&bar_area(path.clone())) {
            Some(HitSpot::Row(index)) => Some(index),
            _ => None,
        };
        let mut painter = Painter {
            out,
            style,
            fonts: views.fonts(),
        };
        let area = rect.area();
        let size = (area.width as f32, area.height);
        painter.part(area, |painter| painter.crumbs(size, &parts, hovered));
    }
}
