//! Хлебные крошки под текстом: показывают, в каких частях структуры файла стоит курсор; щелчок по
//! части ставит курсор в её начало.

use std::path::PathBuf;

use pepe_core::TextPosition;
use pepe_lib::{
    hints::breadcrumbs::{Symbol, enclosing_symbols},
    lang::syntax::edit_tracking::position_after_edit,
};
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
        view::{Caret, CaretView, Journal, Text, TextView},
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

/// Части структуры файла `outline`, в которых стоит курсор `caret`, начиная с внешней.
fn breadcrumb_symbols(
    (text, caret, outline): (Option<&TextView>, Option<&CaretView>, Option<&OutlineView>),
) -> Vec<Symbol> {
    let (Some(_), Some(caret), Some(outline)) = (text, caret, outline) else {
        return Vec::new();
    };

    enclosing_symbols(&outline.file_structure.symbols, caret.position)
        .into_iter()
        .cloned()
        .collect()
}

impl ComputeView<Breadcrumbs> for BreadcrumbsBar {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> Vec<String> {
        let inputs = (
            views.read::<Text>(path),
            views.read::<Caret>(path),
            views.read::<Outline>(path),
        );

        breadcrumb_symbols(inputs)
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
    /// Полоса стоит под текстом и колонкой авторов: `Panes` оставляет для неё место.
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> PlaceView {
        let Some((_, text_place)) = views.place(&text_area(path.clone())) else {
            return PlaceView::default();
        };
        let text_rect = text_place.rect;
        let blame_area = AreaKey {
            component: crate::exec::ComponentId::Vcs,
            area: AreaId::Blame(path.clone()),
        };
        let blame_left = views.place(&blame_area).map(|(_, place)| place.rect.x);
        let left = blame_left.map_or(text_rect.x, |left| left.min(text_rect.x));
        let height = views.style().scale.size(BREADCRUMBS_HEIGHT) as f64;

        Rect::new(
            left,
            text_rect.y + text_rect.height,
            text_rect.x + text_rect.width - left,
            height,
        )
        .into()
    }
}

/// Показываются ли крошки у текста `path`: сервер его языка готов и отдаёт структуру файла.
fn has_breadcrumbs(path: &PathBuf, views: &ViewReader) -> bool {
    let Some(text) = views.read::<Text>(path).filter(|text| text.is_supported) else {
        return false;
    };
    let module = text.served_as().map(|language| language.module());

    module.is_some_and(|module| {
        views
            .read::<LanguageServer>(&module)
            .is_some_and(|server| server.symbols)
    })
}

impl Hints {
    /// Обновляет полосы показанных текстов. Пока открыт поиск по проекту, в активной панели полосы
    /// нет.
    pub(super) fn update_breadcrumbs(&mut self, cx: &mut Cx<Self>) {
        let views = cx.views();
        let is_grep_open = views
            .read::<Prompt>(&())
            .is_some_and(|prompt| prompt.kind == SearchKind::Grep);
        let paths: Vec<PathBuf> = views
            .read::<ShownFiles>(&())
            .map_or(Vec::new(), |shown_files| {
                let active = shown_files.active().filter(|_| !is_grep_open);
                let paths = shown_files.inactive().chain(active);

                paths
                    .filter(|path| has_breadcrumbs(path, &views))
                    .cloned()
                    .collect()
            });
        for path in self.breadcrumbs.ids() {
            if !paths.contains(&path) {
                self.breadcrumbs.remove(&path, cx);
            }
        }
        for path in paths {
            if self.breadcrumbs.get(&path).is_none() {
                self.breadcrumbs.insert(path, BreadcrumbsBar, cx);
            }
        }
    }

    /// Ставит курсор в начало части `index` хлебных крошек и записывает переход в историю.
    pub(super) fn open_breadcrumb(path: &PathBuf, index: usize, cx: &mut Cx<Self>) {
        let views = cx.views();
        let inputs = (
            views.read::<Text>(path),
            views.read::<Caret>(path),
            views.read::<Outline>(path),
        );
        let Some(start) = breadcrumb_symbols(inputs)
            .get(index)
            .map(|symbol| symbol.start)
        else {
            return;
        };
        // Структура могла отстать от текста: место сдвигается за правками после неё.
        let edits = inputs
            .2
            .and_then(|outline| views.read::<Journal>(path)?.changes_since(outline.revision));
        let ((line, column), _) = position_after_edit(
            (start.line, start.column),
            &edits.unwrap_or_default(),
            |place| place.chars,
        );
        let start = TextPosition { line, column };
        let target = JumpTarget {
            at: start,
            end: None,
            center: true,
            utf16: false,
        };
        let (path, cause) = (path.clone(), JumpCause::Jump);
        cx.send(TextsMsg::MoveCaret {
            path,
            at: target,
            cause,
        });
    }

    /// Часть хлебных крошек под точкой `point`.
    pub(super) fn breadcrumb_hit(path: &PathBuf, point: Point, views: &ViewReader) -> HitInfo {
        let Some((_, bar_place)) = views.place(&bar_area(path.clone())) else {
            return HitInfo::default();
        };
        let rect = bar_place.rect;
        let names = views.read::<Breadcrumbs>(path).cloned().unwrap_or_default();
        let rects = crumb_rects(
            (views.style(), views.fonts()),
            (rect.width as f32, rect.height as usize),
            &names,
        );
        let (x, y) = ((point.x - rect.x) as f32, (point.y - rect.y) as i32);
        let hovered_index = rects.iter().position(|crumb| {
            (crumb.left..crumb.right()).contains(&x)
                && (crumb.top..crumb.top + crumb.height as i32).contains(&y)
        });

        match hovered_index {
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
        let names = views.read::<Breadcrumbs>(path).cloned().unwrap_or_default();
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
        painter.part(area, |painter| painter.crumbs(size, &names, hovered));
    }
}
