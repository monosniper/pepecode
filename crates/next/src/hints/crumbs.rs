//! Хлебные крошки внизу острова под текстом: путь к курсору по строению файла от сервера; щелчок
//! по части - курсор в её начало.

use std::path::PathBuf;

use pepe_lib::hints::crumbs::{Symbol, path as crumbs_path, symbols};
use pepe_ui::draw::{
    Display, Look,
    pen::{CRUMBS, Pen, crumb_spots},
};

use super::{Hints, view::Crumbs};
use crate::{
    exec::{
        Cx, Reader, Seen, View,
        input::{Cursor as Pointer, Source, Under},
        view::{Area, AreaId, AreaKind, AreaRef, AreaView, Place, PlaceView, Point, Rect},
    },
    panes::view::{Shown, text_area},
    search::view::{Kind, Prompt},
    servers::view::{Outline, OutlineView, Served},
    texts::{
        msg::{Aim, Cause, TextsMsg},
        view::{Caret, CaretView, Text, TextView},
    },
};

/// Полоса крошек показанного текста.
pub(super) struct Bar;

pub(super) fn bar_area(path: PathBuf) -> AreaRef {
    AreaRef {
        part: crate::exec::Part::Hints,
        area: AreaId::Crumbs(path),
    }
}

/// Части строения `outline`, в которых стоит курсор `caret` текста `text`, от внешней.
fn parts(
    (text, caret, outline): (Option<&TextView>, Option<&CaretView>, Option<&OutlineView>),
) -> Vec<Symbol> {
    let (Some(text), Some(caret), Some(outline)) = (text, caret, outline) else {
        return Vec::new();
    };
    let found = symbols(Some((*outline.symbols).clone()), &text.snapshot);

    crumbs_path(&found, caret.cursor)
        .into_iter()
        .cloned()
        .collect()
}

impl View<Crumbs> for Bar {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> Vec<String> {
        let read = (
            seen.see::<Text>(path),
            seen.see::<Caret>(path),
            seen.see::<Outline>(path),
        );

        parts(read).into_iter().map(|symbol| symbol.name).collect()
    }
}

impl View<Area> for Bar {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> AreaView {
        AreaView::plain(AreaKind::Pane)
    }
}

impl View<Place> for Bar {
    /// Под текстом и колонкой авторов, которые `Panes` для неё поднял.
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> PlaceView {
        let Some((_, text)) = seen.place(&text_area(path.clone())) else {
            return PlaceView::default();
        };
        let text = text.rect;
        let blame = AreaRef {
            part: crate::exec::Part::Vcs,
            area: AreaId::Blame(path.clone()),
        };
        let blame = seen.place(&blame).map(|(_, place)| place.rect.x);
        let left = blame.map_or(text.x, |left| left.min(text.x));
        let height = seen.look().scale.size(CRUMBS) as f64;

        Rect::new(
            left,
            text.y + text.height,
            text.x + text.width - left,
            height,
        )
        .into()
    }
}

/// У текста `path` крошки: поддержан, язык включён и в пределе, готовый сервер языка отдаёт
/// строение.
fn has(path: &PathBuf, seen: &Seen) -> bool {
    let Some(text) = seen.see::<Text>(path).filter(|text| text.supported) else {
        return false;
    };
    let module = text.parsed_as().map(|language| language.module());

    module.is_some_and(|module| seen.see::<Served>(&module).is_some_and(|it| it.symbols))
}

impl Hints {
    /// Полосы показанных текстов с крошками; под окошком поиска по проекту у активной панели её
    /// нет.
    pub(super) fn bars(&mut self, cx: &mut Cx<Self>) {
        let seen = cx.seen();
        let grepping = seen
            .see::<Prompt>(&())
            .is_some_and(|it| it.kind == Kind::Grep);
        let wanted: Vec<PathBuf> = seen.see::<Shown>(&()).map_or(Vec::new(), |shown| {
            let active = usize::from(shown.right);
            let sides = shown.shown.iter().enumerate();
            let sides = sides.filter(|(side, _)| !(grepping && *side == active));

            (sides.filter_map(|(_, path)| path.clone()))
                .filter(|path| has(path, &seen))
                .collect()
        });
        for path in self.crumbs.ids() {
            if !wanted.contains(&path) {
                self.crumbs.remove(&path, cx);
            }
        }
        for path in wanted {
            if self.crumbs.get(&path).is_none() {
                self.crumbs.insert(path, Bar, cx);
            }
        }
    }

    /// Нажата часть `index` крошек текста `path`: курсор - в её начало с записью в историю.
    pub(super) fn crumb(path: &PathBuf, index: usize, cx: &mut Cx<Self>) {
        let seen = cx.seen();
        let read = (
            seen.see::<Text>(path),
            seen.see::<Caret>(path),
            seen.see::<Outline>(path),
        );
        let Some(start) = parts(read).get(index).map(|it| it.start) else {
            return;
        };
        let at = Aim {
            at: start,
            end: None,
            center: true,
            utf16: false,
        };
        let (path, cause) = (path.clone(), Cause::Jump);
        cx.to(TextsMsg::Go { path, at, cause });
    }

    /// Над частью крошек - её номер.
    pub(super) fn crumb_under(path: &PathBuf, at: Point, seen: &Seen) -> Under {
        let Some((_, place)) = seen.place(&bar_area(path.clone())) else {
            return Under::default();
        };
        let rect = place.rect;
        let parts = seen.see::<Crumbs>(path).cloned().unwrap_or_default();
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
            Some(index) => Under {
                source: Source::Row(index),
                cursor: Pointer::Pointer,
                ..Under::default()
            },
            None => Under::default(),
        }
    }

    pub(super) fn crumbs_paint(
        path: &PathBuf,
        rect: Rect,
        (look, seen): (&Look, &Seen),
        out: &mut Display,
    ) {
        let parts = seen.see::<Crumbs>(path).cloned().unwrap_or_default();
        let lit = match seen.hot(&bar_area(path.clone())) {
            Some(Source::Row(index)) => Some(index),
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
