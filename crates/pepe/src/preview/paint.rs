//! Место, раскладка и рисование предпросмотра; что под точкой.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_lib::viewers::{preview::Preview as Ready, zoom::zoom_in};
use pepe_ui::draw::{
    self, DrawList, UiStyle,
    layout::SPACE,
    pen::{
        Document, DocumentHit, ImageView, MarkdownSpot, Pen, PreviewSpot, TableText, ViewSpot,
        zoom_off,
    },
};

use super::{TextPreview, view::preview_area};
use crate::{
    exec::{
        ViewReader,
        input::{Cursor, HitInfo, InputSource, PassThrough},
        view::{Point, Rect},
    },
    panes::view::{PaneRects, text_area},
    texts::view::{Caret, Text, Viewport},
    widget::with_measuring_pen,
};

/// Место предпросмотра `path` без границы над текстом и зазор перед ним; нет места - не на
/// экране.
fn place(path: &Path, seen: &ViewReader) -> Option<(Rect, usize)> {
    seen.place(&preview_area(path.to_owned()))?;
    let (area, gap) = seen.read::<PaneRects>(&())?.1?;

    Some((area.into(), gap))
}

/// Место картинки SVG `path`.
pub(super) fn svg_area(path: &Path, seen: &ViewReader) -> Option<Rect> {
    place(path, seen).map(|(rect, _)| rect)
}

/// Левый край текста и правый край предпросмотра `path`: по ним тянут границу.
pub(super) fn divider_range(path: &Path, seen: &ViewReader) -> Option<(f64, f64)> {
    let (rect, _) = place(path, seen)?;
    let text = seen.place(&text_area(path.to_owned()))?.1.rect;

    Some((text.x, rect.x + rect.width))
}

/// Доля прокрутки текста `path` в `now`: нарисованный верх (с плавной прокруткой) к последнему
/// ряду.
fn scroll_fraction(path: &PathBuf, seen: &ViewReader, now: Instant) -> f32 {
    let Some(view) = seen.read::<Viewport>(path) else {
        return 0.0;
    };
    let rows = (view.total.saturating_sub(1)).max(1) as f32;
    let top = view.top
        + view
            .vertical_animation
            .map_or(0.0, |glide| glide.offset(now));

    (top as f32 / rows).clamp(0.0, 1.0)
}

/// Markdown, разложенный по месту предпросмотра.
pub(super) struct MarkdownLayout {
    pub(super) document: Document,
    rect: Rect,
    shift: f32,
}

/// Раскладка Markdown текста `path` по его месту; не Markdown или нет места - `None`.
pub(super) fn markdown_layout(
    path: &PathBuf,
    shot: &TextPreview,
    (seen, now): (&ViewReader, Instant),
) -> Option<MarkdownLayout> {
    let Some(Ready::Markdown(blocks)) = &shot.parsed else {
        return None;
    };
    let (rect, _) = place(path, seen)?;
    let area = rect.area();
    let document = with_measuring_pen(seen.look(), seen.fonts(), |pen| {
        pen.markdown_layout(blocks, area.width)
    });
    let shift = document.shift(area.height, scroll_fraction(path, seen, now));

    Some(MarkdownLayout {
        document,
        rect,
        shift,
    })
}

impl MarkdownLayout {
    fn local(&self, at: Point) -> (f32, f32) {
        ((at.x - self.rect.x) as f32, (at.y - self.rect.y) as f32)
    }

    /// Место текста под точкой окна `at`.
    pub(super) fn spot(&self, at: Point, seen: &ViewReader) -> Option<MarkdownSpot> {
        let local = self.local(at);

        with_measuring_pen(seen.look(), seen.fonts(), |pen| {
            self.document.spot(local, self.shift, pen)
        })
    }

    fn pointed(&self, at: Point, seen: &ViewReader) -> DocumentHit {
        let local = self.local(at);

        with_measuring_pen(seen.look(), seen.fonts(), |pen| {
            self.document.hit_at(local, self.shift, pen)
        })
    }

    /// Адрес ссылки под точкой окна `at`.
    pub(super) fn link(&self, at: Point, seen: &ViewReader) -> Option<String> {
        match self.pointed(at, seen) {
            DocumentHit::Link(url) => Some(url),
            _ => None,
        }
    }
}

/// Что под точкой `at` предпросмотра `path`: граница, ссылка, текст, кнопки масштаба и картинка
/// SVG. Колесо над Markdown и таблицей идёт мимо.
pub(super) fn under(
    path: &PathBuf,
    shot: &TextPreview,
    (at, now): (Point, Instant),
    seen: &ViewReader,
) -> HitInfo {
    let Some((rect, gap)) = place(path, seen) else {
        return HitInfo::default();
    };
    let at_spot = |source, cursor| HitInfo {
        source: InputSource::Preview(source),
        cursor,
        ..HitInfo::default()
    };
    // Граница во всю высоту: зазор перед панелью таблицы или по половине зазора у текста.
    let grip = match gap {
        0 => f64::from(SPACE * seen.look().scale.ui) / 2.0,
        gap => gap as f64,
    };
    if at.x - rect.x < grip {
        return at_spot(PreviewSpot::Grip, Cursor::EwResize);
    }
    if !rect.contains(at) {
        let past = PassThrough {
            press: true,
            hover: true,
            wheel: true,
            ..PassThrough::default()
        };
        return HitInfo {
            passes_through: past,
            ..HitInfo::default()
        };
    }
    match &shot.parsed {
        Some(Ready::Markdown(_)) => {
            let Some(laid) = markdown_layout(path, shot, (seen, now)) else {
                return HitInfo::default();
            };
            let spot = laid
                .spot(at, seen)
                .map_or((0, 0), |it| (it.block, it.offset));
            let (source, cursor) = match laid.pointed(at, seen) {
                DocumentHit::Link(_) => (PreviewSpot::Link, Cursor::Pointer),
                DocumentHit::Text => (PreviewSpot::Text, Cursor::Text),
                DocumentHit::Nothing => (PreviewSpot::Text, Cursor::Default),
            };

            HitInfo {
                click_group: spot,
                ..at_spot(source, cursor)
            }
        }
        Some(Ready::Svg(svg)) => {
            let Some(picture) = &svg.picture else {
                return HitInfo::default();
            };
            let room = (rect.width as usize, rect.height as usize);
            let zoom = zoom_in(picture, shot.zoom, room).scale;
            let local = (at.x - rect.x, at.y - rect.y);
            let (_, places) =
                with_measuring_pen(seen.look(), seen.fonts(), |pen| pen.zoom_places(room));
            match places.into_iter().find(|(_, place)| place.contains(local)) {
                Some((button, _)) if zoom_off(button, zoom) => HitInfo::default(),
                Some((button, _)) => at_spot(PreviewSpot::Zoom(button), Cursor::Pointer),
                None => at_spot(PreviewSpot::Picture, Cursor::Grab),
            }
        }
        _ => HitInfo::default(),
    }
}

/// Предпросмотр `path` в месте `rect`: таблица, Markdown с выделенным `chosen` или SVG; не
/// разобранное - пусто, без мигания чужим содержимым.
pub(super) fn paint(
    path: &PathBuf,
    (shot, chosen): (&TextPreview, Option<(MarkdownSpot, MarkdownSpot)>),
    now: Instant,
    (look, seen): (&UiStyle, &ViewReader),
    out: &mut DrawList,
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
    match &shot.parsed {
        Some(Ready::Table(shape)) => {
            let (Some(text), Some(view), Some(caret)) = (
                seen.read::<Text>(path),
                seen.read::<Viewport>(path),
                seen.read::<Caret>(path),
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
            let lit = match seen.hovered_source(&preview_area(path.clone())) {
                Some(InputSource::Preview(PreviewSpot::Zoom(button))) => {
                    Some(ViewSpot::Zoom(button))
                }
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
            let laid = markdown_layout(path, shot, (seen, now));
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
        return (it.row_in_line == 0).then_some(it.line);
    }
    let last = rows.last()?;

    Some(last.line + (index - (rows.len() - 1)))
}
