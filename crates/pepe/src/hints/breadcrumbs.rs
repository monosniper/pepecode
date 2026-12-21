//! Хлебные крошки внизу панели под текстом: путь к курсору по структуре файла от сервера;
//! щелчок по части - курсор в её начало.

use std::path::PathBuf;

use pepe_lib::hints::breadcrumbs::{Symbol, path as crumbs_path};
use pepe_ui::draw::{
    DrawList, UiStyle,
    pen::{BREADCRUMBS_HEIGHT, Pen, crumb_spots},
};

use super::{Hints, view::Breadcrumbs};
use crate::{
    exec::{
        ComputeView, Cx, TrackingReader, ViewReader,
        input::{Cursor as Pointer, HitInfo, InputSource},
        view::{Area, AreaId, AreaKind, AreaRef, AreaView, Place, PlaceView, Point, Rect},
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

pub(super) fn bar_area(path: PathBuf) -> AreaRef {
    AreaRef {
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

    crumbs_path(&outline.found, caret.cursor)
        .into_iter()
        .cloned()
        .collect()
}

impl ComputeView<Breadcrumbs> for BreadcrumbsBar {
    fn compute_view(&self, path: &PathBuf, seen: &mut TrackingReader) -> Vec<String> {
        let read = (
            seen.read::<Text>(path),
            seen.read::<Caret>(path),
            seen.read::<Outline>(path),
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
    fn compute_view(&self, path: &PathBuf, seen: &mut TrackingReader) -> PlaceView {
        let Some((_, text)) = seen.place(&text_area(path.clone())) else {
            return PlaceView::default();
        };
        let text = text.rect;
        let blame = AreaRef {
            component: crate::exec::ComponentId::Vcs,
            area: AreaId::Blame(path.clone()),
        };
        let blame = seen.place(&blame).map(|(_, place)| place.rect.x);
        let left = blame.map_or(text.x, |left| left.min(text.x));
        let height = seen.look().scale.size(BREADCRUMBS_HEIGHT) as f64;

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
fn has_breadcrumbs(path: &PathBuf, seen: &ViewReader) -> bool {
    let Some(text) = seen.read::<Text>(path).filter(|text| text.supported) else {
        return false;
    };
    let module = text.parsed_as().map(|language| language.module());

    module.is_some_and(|module| {
        seen.read::<LanguageServer>(&module)
            .is_some_and(|it| it.symbols)
    })
}

impl Hints {
    /// Полосы показанных текстов с хлебными крошками; под окошком поиска по проекту у активной
    /// панели её нет.
    pub(super) fn update_bars(&mut self, cx: &mut Cx<Self>) {
        let seen = cx.views();
        let grepping = seen
            .read::<Prompt>(&())
            .is_some_and(|it| it.kind == SearchKind::Grep);
        let wanted: Vec<PathBuf> = seen.read::<ShownFiles>(&()).map_or(Vec::new(), |shown| {
            let active = usize::from(shown.right_active);
            let sides = shown.shown.iter().enumerate();
            let sides = sides.filter(|(side, _)| !(grepping && *side == active));

            (sides.filter_map(|(_, path)| path.clone()))
                .filter(|path| has_breadcrumbs(path, &seen))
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
        let seen = cx.views();
        let read = (
            seen.read::<Text>(path),
            seen.read::<Caret>(path),
            seen.read::<Outline>(path),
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
        cx.send(TextsMsg::MoveCursor { path, at, cause });
    }

    /// Над частью хлебных крошек - её номер.
    pub(super) fn breadcrumb_under(path: &PathBuf, at: Point, seen: &ViewReader) -> HitInfo {
        let Some((_, place)) = seen.place(&bar_area(path.clone())) else {
            return HitInfo::default();
        };
        let rect = place.rect;
        let parts = seen.read::<Breadcrumbs>(path).cloned().unwrap_or_default();
        let spots = crumb_spots(
            (seen.look(), seen.fonts()),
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
                source: InputSource::Row(index),
                cursor: Pointer::Pointer,
                ..HitInfo::default()
            },
            None => HitInfo::default(),
        }
    }

    pub(super) fn paint_breadcrumbs(
        path: &PathBuf,
        rect: Rect,
        (look, seen): (&UiStyle, &ViewReader),
        out: &mut DrawList,
    ) {
        let parts = seen.read::<Breadcrumbs>(path).cloned().unwrap_or_default();
        let lit = match seen.hovered_source(&bar_area(path.clone())) {
            Some(InputSource::Row(index)) => Some(index),
            _ => None,
        };
        let mut pen = Pen {
            out,
            look,
            fonts: seen.fonts(),
        };
        let area = rect.area();
        let size = (area.width as f32, area.height);
        pen.part(area, |pen| pen.crumbs(size, &parts, lit));
    }
}
