//! Место, раскладка и рисование предпросмотра; что под точкой.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_lib::viewers::{preview::PreviewContent, zoom::zoom_in};
use pepe_ui::draw::{
    self, DrawList, UiStyle,
    layout::SPACE,
    parts::{
        Document, DocumentSpot, ImageView, MarkdownPosition, Painter, PreviewSpot, TableText,
        ViewerSpot, is_zoom_disabled,
    },
};

use super::{TextPreview, view::preview_area};
use crate::{
    exec::{
        ViewReader,
        input::{CursorIcon, HitInfo, HitSpot, PassThrough},
        view::{Point, Rect},
    },
    panes::view::{PaneRects, text_area},
    texts::view::{Caret, Text, Viewport},
    widget::with_measuring_pen,
};

/// Место предпросмотра `path` без границы над текстом и зазор перед ним; нет места - не на
/// экране.
fn preview_rect(path: &Path, views: &ViewReader) -> Option<(Rect, usize)> {
    views.place(&preview_area(path.to_owned()))?;
    let (area, gap) = views.read::<PaneRects>(&())?.1?;

    Some((area.into(), gap))
}

/// Место картинки SVG `path`.
pub(super) fn svg_area(path: &Path, views: &ViewReader) -> Option<Rect> {
    preview_rect(path, views).map(|(rect, _)| rect)
}

/// Левый край текста и правый край предпросмотра `path`: по ним тянут границу.
pub(super) fn divider_range(path: &Path, views: &ViewReader) -> Option<(f64, f64)> {
    let (rect, _) = preview_rect(path, views)?;
    let text = views.place(&text_area(path.to_owned()))?.1.rect;

    Some((text.x, rect.x + rect.width))
}

/// Доля прокрутки текста `path` в `now`: нарисованный верх (с плавной прокруткой) к последнему
/// ряду.
fn scroll_fraction(path: &PathBuf, views: &ViewReader, now: Instant) -> f32 {
    let Some(view) = views.read::<Viewport>(path) else {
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
    (views, now): (&ViewReader, Instant),
) -> Option<MarkdownLayout> {
    let Some(PreviewContent::Markdown(blocks)) = &shot.parsed else {
        return None;
    };
    let (rect, _) = preview_rect(path, views)?;
    let area = rect.area();
    let document = with_measuring_pen(views.style(), views.fonts(), |painter| {
        painter.markdown_layout(blocks, area.width)
    });
    let shift = document.shift(area.height, scroll_fraction(path, views, now));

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
    pub(super) fn position_at(&self, at: Point, views: &ViewReader) -> Option<MarkdownPosition> {
        let local = self.local(at);

        with_measuring_pen(views.style(), views.fonts(), |painter| {
            self.document.position_at(local, self.shift, painter)
        })
    }

    fn pointed(&self, at: Point, views: &ViewReader) -> DocumentSpot {
        let local = self.local(at);

        with_measuring_pen(views.style(), views.fonts(), |painter| {
            self.document.hit_at(local, self.shift, painter)
        })
    }

    /// Адрес ссылки под точкой окна `at`.
    pub(super) fn link(&self, at: Point, views: &ViewReader) -> Option<String> {
        match self.pointed(at, views) {
            DocumentSpot::Link(url) => Some(url),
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
    views: &ViewReader,
) -> HitInfo {
    let Some((rect, gap)) = preview_rect(path, views) else {
        return HitInfo::default();
    };
    let at_spot = |hit_spot, cursor_icon| HitInfo {
        spot: HitSpot::Preview(hit_spot),
        cursor_icon,
        ..HitInfo::default()
    };
    // Граница во всю высоту: зазор перед панелью таблицы или по половине зазора у текста.
    let grab_width = match gap {
        0 => f64::from(SPACE * views.style().scale.ui) / 2.0,
        gap => gap as f64,
    };
    if at.x - rect.x < grab_width {
        return at_spot(PreviewSpot::Grip, CursorIcon::EwResize);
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
        Some(PreviewContent::Markdown(_)) => {
            let Some(laid) = markdown_layout(path, shot, (views, now)) else {
                return HitInfo::default();
            };
            let click_group = laid
                .position_at(at, views)
                .map_or((0, 0), |it| (it.block, it.offset));
            let (spot, cursor_icon) = match laid.pointed(at, views) {
                DocumentSpot::Link(_) => (PreviewSpot::Link, CursorIcon::Pointer),
                DocumentSpot::Text => (PreviewSpot::Text, CursorIcon::Text),
                DocumentSpot::Nothing => (PreviewSpot::Text, CursorIcon::Default),
            };

            HitInfo {
                click_group,
                ..at_spot(spot, cursor_icon)
            }
        }
        Some(PreviewContent::Svg(svg)) => {
            let Some(picture) = &svg.picture else {
                return HitInfo::default();
            };
            let room = (rect.width as usize, rect.height as usize);
            let zoom = zoom_in(picture, shot.zoom, room).scale;
            let local = (at.x - rect.x, at.y - rect.y);
            let (_, places) = with_measuring_pen(views.style(), views.fonts(), |painter| {
                painter.zoom_button_rects(room)
            });
            match places.into_iter().find(|(_, place)| place.contains(local)) {
                Some((button, _)) if is_zoom_disabled(button, zoom) => HitInfo::default(),
                Some((button, _)) => at_spot(PreviewSpot::Zoom(button), CursorIcon::Pointer),
                None => at_spot(PreviewSpot::Picture, CursorIcon::Grab),
            }
        }
        _ => HitInfo::default(),
    }
}

/// Предпросмотр `path` в месте `rect`: таблица, Markdown с выделенным `chosen` или SVG; не
/// разобранное - пусто, без мигания чужим содержимым.
pub(super) fn paint(
    path: &PathBuf,
    (shot, chosen): (&TextPreview, Option<(MarkdownPosition, MarkdownPosition)>),
    now: Instant,
    (style, views): (&UiStyle, &ViewReader),
    out: &mut DrawList,
) {
    let Some((rect, gap)) = preview_rect(path, views) else {
        return;
    };
    let whole = rect.area();
    let within = draw::PixelRect {
        left: whole.left + gap,
        width: whole.width.saturating_sub(gap),
        ..whole
    };
    let room = (within.width, within.height);
    let painter = &mut Painter {
        out,
        style,
        fonts: views.fonts(),
    };
    match &shot.parsed {
        Some(PreviewContent::Table(shape)) => {
            let (Some(text), Some(view), Some(caret)) = (
                views.read::<Text>(path),
                views.read::<Viewport>(path),
                views.read::<Caret>(path),
            ) else {
                return;
            };
            let snapshot = &text.snapshot;
            let line = |index: usize| snapshot.line(index);
            let cause = view.top.floor() as usize;
            let first = |row: usize| first_line(&view.rows, cause, row);
            let sheet = TableText {
                shape,
                lines: snapshot.line_count(),
                line: &line,
                rows: view.total,
                first: &first,
                position: (caret.position.line, caret.position.column),
                top: view.top,
            };
            painter.part(within, |painter| painter.table(room, &sheet));
        }
        Some(PreviewContent::Svg(svg)) => {
            let hovered = match views.hovered_spot(&preview_area(path.clone())) {
                Some(HitSpot::Preview(PreviewSpot::Zoom(button))) => Some(ViewerSpot::Zoom(button)),
                _ => None,
            };
            let shot_view = svg.picture.as_ref().map(|picture| ImageView {
                picture,
                zoom: zoom_in(picture, shot.zoom, room),
                frame: 0,
                video: false,
            });
            let error = svg.error.as_deref();
            painter.part(within, |painter| {
                painter.svg(room, (shot_view, error), hovered)
            });
        }
        ready => {
            let laid = markdown_layout(path, shot, (views, now));
            let empty;
            let (document, shift) = match &laid {
                Some(laid) if matches!(ready, Some(PreviewContent::Markdown(_))) => {
                    (&laid.document, laid.shift)
                }
                _ => {
                    empty = Document::default();
                    (&empty, 0.0)
                }
            };
            painter.part(within, |painter| {
                painter.markdown(room, document, shift, chosen)
            });
        }
    }
}

/// Строка, которая начинается в ряду `row`, по видимым рядам `rows` с ряда `cause`; ряды ниже
/// видимых - по строке на ряд.
// Ограничение: ряды ниже видимых текста считаются без переноса и свёрток; брать их у `Texts`, если
// таблица крупным кодом станет выше текста.
fn first_line(rows: &[crate::texts::view::Row], cause: usize, row: usize) -> Option<usize> {
    let index = row.checked_sub(cause)?;
    if let Some(it) = rows.get(index) {
        return (it.row_in_line == 0).then_some(it.line);
    }
    let last = rows.last()?;

    Some(last.line + (index - (rows.len() - 1)))
}
