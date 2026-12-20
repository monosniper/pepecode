//! Место, раскладка и рисование предпросмотра; что под точкой.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_lib::viewers::{preview::Preview as Ready, zoom::zoom_in};
use pepe_ui::{
    draw::base::{ImageView, MarkdownSpot, SPACE},
    draw::{
        self, Display, Look,
        pen::{AsideSpot, Document, Pen, Pointed, TableText, ViewSpot, zoom_off},
    },
};

use super::{Shot, view::preview_area};
use crate::{
    exec::{
        Seen,
        input::{Cursor, Past, Source, Under},
        view::{Point, Rect},
    },
    panes::view::{Islands, text_area},
    texts::view::{Caret, Text, Viewport},
    widget::measured,
};

/// Место предпросмотра `path` без границы над текстом и зазор перед ним; нет места - не на
/// экране.
fn place(path: &Path, seen: &Seen) -> Option<(Rect, usize)> {
    seen.place(&preview_area(path.to_owned()))?;
    let (area, gap) = seen.see::<Islands>(&())?.1?;

    Some((area.into(), gap))
}

/// Место картинки SVG `path`.
pub(super) fn room(path: &Path, seen: &Seen) -> Option<Rect> {
    place(path, seen).map(|(rect, _)| rect)
}

/// Левый край текста и правый край предпросмотра `path`: по ним ведут границу.
pub(super) fn span(path: &Path, seen: &Seen) -> Option<(f64, f64)> {
    let (rect, _) = place(path, seen)?;
    let text = seen.place(&text_area(path.to_owned()))?.1.rect;

    Some((text.x, rect.x + rect.width))
}

/// Доля прокрутки текста `path` в `now`: нарисованный верх (с доездом) к последнему ряду.
fn share(path: &PathBuf, seen: &Seen, now: Instant) -> f32 {
    let Some(view) = seen.see::<Viewport>(path) else {
        return 0.0;
    };
    let rows = (view.total.saturating_sub(1)).max(1) as f32;
    let top = view.top + view.glide.map_or(0.0, |glide| glide.left(now));

    (top as f32 / rows).clamp(0.0, 1.0)
}

/// Markdown, разложенный по месту предпросмотра.
pub(super) struct Laid {
    pub(super) document: Document,
    rect: Rect,
    shift: f32,
}

/// Раскладка Markdown текста `path` по его месту; не Markdown или нет места - `None`.
pub(super) fn laid(path: &PathBuf, shot: &Shot, (seen, now): (&Seen, Instant)) -> Option<Laid> {
    let Some(Ready::Markdown(blocks)) = &shot.ready else {
        return None;
    };
    let (rect, _) = place(path, seen)?;
    let area = rect.area();
    let document = measured(seen.look(), seen.fonts(), |pen| {
        pen.markdown_layout(blocks, area.width)
    });
    let shift = document.shift(area.height, share(path, seen, now));

    Some(Laid {
        document,
        rect,
        shift,
    })
}

impl Laid {
    fn local(&self, at: Point) -> (f32, f32) {
        ((at.x - self.rect.x) as f32, (at.y - self.rect.y) as f32)
    }

    /// Место текста под точкой окна `at`.
    pub(super) fn spot(&self, at: Point, seen: &Seen) -> Option<MarkdownSpot> {
        let local = self.local(at);

        measured(seen.look(), seen.fonts(), |pen| {
            self.document.spot(local, self.shift, pen)
        })
    }

    fn pointed(&self, at: Point, seen: &Seen) -> Pointed {
        let local = self.local(at);

        measured(seen.look(), seen.fonts(), |pen| {
            self.document.pointed(local, self.shift, pen)
        })
    }

    /// Адрес ссылки под точкой окна `at`.
    pub(super) fn link(&self, at: Point, seen: &Seen) -> Option<String> {
        match self.pointed(at, seen) {
            Pointed::Link(url) => Some(url),
            _ => None,
        }
    }
}

/// Что под точкой `at` предпросмотра `path`: граница, ссылка, текст, кнопки масштаба и картинка
/// SVG. Колесо над Markdown и таблицей идёт мимо.
pub(super) fn under(
    path: &PathBuf,
    shot: &Shot,
    (at, now): (Point, Instant),
    seen: &Seen,
) -> Under {
    let Some((rect, gap)) = place(path, seen) else {
        return Under::default();
    };
    let at_spot = |source, cursor| Under {
        source: Source::Aside(source),
        cursor,
        ..Under::default()
    };
    // Граница во всю высоту: зазор перед островом таблицы или по половине зазора у текста.
    let grip = match gap {
        0 => f64::from(SPACE * seen.look().scale.ui) / 2.0,
        gap => gap as f64,
    };
    if at.x - rect.x < grip {
        return at_spot(AsideSpot::Grip, Cursor::EwResize);
    }
    if !rect.has(at) {
        let past = Past {
            press: true,
            hover: true,
            wheel: true,
            ..Past::default()
        };
        return Under {
            past,
            ..Under::default()
        };
    }
    match &shot.ready {
        Some(Ready::Markdown(_)) => {
            let Some(laid) = laid(path, shot, (seen, now)) else {
                return Under::default();
            };
            let spot = laid
                .spot(at, seen)
                .map_or((0, 0), |it| (it.block, it.offset));
            let (source, cursor) = match laid.pointed(at, seen) {
                Pointed::Link(_) => (AsideSpot::Link, Cursor::Pointer),
                Pointed::Text => (AsideSpot::Text, Cursor::Text),
                Pointed::Nothing => (AsideSpot::Text, Cursor::Default),
            };

            Under {
                spot,
                ..at_spot(source, cursor)
            }
        }
        Some(Ready::Svg(svg)) => {
            let Some(picture) = &svg.picture else {
                return Under::default();
            };
            let room = (rect.width as usize, rect.height as usize);
            let zoom = zoom_in(picture, shot.zoom, room).scale;
            let local = (at.x - rect.x, at.y - rect.y);
            let (_, places) = measured(seen.look(), seen.fonts(), |pen| pen.zoom_places(room));
            match places.into_iter().find(|(_, place)| place.contains(local)) {
                Some((button, _)) if zoom_off(button, zoom) => Under::default(),
                Some((button, _)) => at_spot(AsideSpot::Zoom(button), Cursor::Pointer),
                None => at_spot(AsideSpot::Picture, Cursor::Grab),
            }
        }
        _ => Under::default(),
    }
}

/// Предпросмотр `path` в месте `rect`: таблица, Markdown с выделенным `chosen` или SVG; не
/// разобранное - пусто, без мигания чужим содержимым.
pub(super) fn paint(
    path: &PathBuf,
    (shot, chosen): (&Shot, Option<(MarkdownSpot, MarkdownSpot)>),
    now: Instant,
    (look, seen): (&Look, &Seen),
    out: &mut Display,
) {
    let Some((rect, gap)) = place(path, seen) else {
        return;
    };
    let whole = rect.area();
    let area = draw::Area {
        left: whole.left + gap,
        width: whole.width.saturating_sub(gap),
        ..whole
    };
    let room = (area.width, area.height);
    let pen = &mut Pen {
        out,
        look,
        fonts: seen.fonts(),
    };
    match &shot.ready {
        Some(Ready::Table(shape)) => {
            let (Some(text), Some(view), Some(caret)) = (
                seen.see::<Text>(path),
                seen.see::<Viewport>(path),
                seen.see::<Caret>(path),
            ) else {
                return;
            };
            let snapshot = &text.snapshot;
            let line = |index: usize| snapshot.line(index);
            let origin = view.top.floor() as usize;
            let first = |row: usize| first_line(&view.rows, origin, row);
            let sheet = TableText {
                shape,
                lines: snapshot.line_count(),
                line: &line,
                rows: view.total,
                first: &first,
                cursor: (caret.cursor.line, caret.cursor.column),
                top: view.top,
            };
            pen.part(area, |pen| pen.table(room, &sheet));
        }
        Some(Ready::Svg(svg)) => {
            let lit = match seen.hot(&preview_area(path.clone())) {
                Some(Source::Aside(AsideSpot::Zoom(button))) => Some(ViewSpot::Zoom(button)),
                _ => None,
            };
            let shot_view = svg.picture.as_ref().map(|picture| ImageView {
                picture,
                zoom: zoom_in(picture, shot.zoom, room),
                frame: 0,
                video: false,
            });
            let error = svg.error.as_deref();
            pen.part(area, |pen| pen.svg(room, (shot_view, error), lit));
        }
        ready => {
            let laid = laid(path, shot, (seen, now));
            let empty;
            let (document, shift) = match &laid {
                Some(laid) if matches!(ready, Some(Ready::Markdown(_))) => {
                    (&laid.document, laid.shift)
                }
                _ => {
                    empty = Document::default();
                    (&empty, 0.0)
                }
            };
            pen.part(area, |pen| pen.markdown(room, document, shift, chosen));
        }
    }
}

/// Строка, которая начинается в ряду `row`, по видимым рядам `rows` с ряда `origin`; ряды ниже
/// видимых - по строке на ряд.
// ponytail: ряды ниже видимых текста считаются без переноса и свёрток; брать их у `Texts`, если
// таблица крупным кодом станет выше текста.
fn first_line(rows: &[crate::texts::view::Row], origin: usize, row: usize) -> Option<usize> {
    let index = row.checked_sub(origin)?;
    if let Some(it) = rows.get(index) {
        return (it.piece == 0).then_some(it.line);
    }
    let last = rows.last()?;

    Some(last.line + (index - (rows.len() - 1)))
}
