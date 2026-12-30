//! Предпросмотр на экране: место, раскладка, рисование и то, что под точкой.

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
        ViewerSpot, WideBlock, is_zoom_disabled, table_page_rows,
    },
};

use super::{TextPreview, view::preview_area, wide::WideScrolls};
use crate::{
    exec::{
        ViewReader,
        input::{CursorIcon, HitInfo, HitSpot, PassThrough},
        view::{Point, Rect},
    },
    panes::view::{PaneRects, text_area},
    texts::view::{Caret, Text, Viewport, ViewportView},
    widget::{
        scroll::max_top,
        scrollbar::{self, ScrollbarAxis},
        with_measuring_pen,
    },
};

/// Место предпросмотра `path` вместе с зазором перед ним и ширина этого зазора; `None` -
/// предпросмотра на экране нет.
fn preview_rect(path: &Path, views: &ViewReader) -> Option<(Rect, usize)> {
    views.place(&preview_area(path.to_owned()))?;
    let (area, gap) = views.read::<PaneRects>(&())?.preview?;

    Some((area.into(), gap))
}

/// Место картинки SVG `path`.
pub(super) fn svg_area(path: &Path, views: &ViewReader) -> Option<Rect> {
    preview_rect(path, views).map(|(rect, _)| rect)
}

/// Левый край текста и правый край предпросмотра `path`: между ними двигается граница.
pub(super) fn divider_range(path: &Path, views: &ViewReader) -> Option<(f64, f64)> {
    let (rect, _) = preview_rect(path, views)?;
    let text = views.place(&text_area(path.to_owned()))?.1.rect;

    Some((text.x, rect.x + rect.width))
}

/// Какая доля текста `path` прокручена в `now`: отношение нарисованного верха к самому нижнему.
fn scroll_fraction(path: &PathBuf, views: &ViewReader, now: Instant) -> f32 {
    let Some(viewport) = views.read::<Viewport>(path) else {
        return 0.0;
    };
    let top = viewport.top
        + viewport
            .vertical_animation
            .map_or(0.0, |animation| animation.offset(now));

    (top / viewport.max_top.max(1.0)).clamp(0.0, 1.0) as f32
}

/// До какого ряда прокручена таблица, в которой видно `page` рядов: до того же, что и текст, а у
/// конца она догоняет его, чтобы последние строки были видны и в таблице.
fn table_top(viewport: &ViewportView, page: usize) -> f64 {
    let hidden_rows = max_top(viewport.total, page) as f64 - viewport.max_top;
    let rows_to_end = viewport.max_top - viewport.top;

    viewport.top + (hidden_rows - rows_to_end).max(0.0)
}

/// Markdown, разложенный по ширине предпросмотра.
pub(super) struct MarkdownLayout {
    pub(super) document: Document,
    rect: Rect,
    shift: f32,
}

/// Раскладывает Markdown текста `path`; `None` - это не Markdown или предпросмотра нет на экране.
pub(super) fn markdown_layout(
    path: &PathBuf,
    text_preview: &TextPreview,
    (views, now): (&ViewReader, Instant),
) -> Option<MarkdownLayout> {
    let Some(PreviewContent::Markdown(blocks)) = &text_preview.parsed_content else {
        return None;
    };
    let (rect, _) = preview_rect(path, views)?;
    let area = rect.area();
    let mut document = with_measuring_pen(views.style(), views.fonts(), |painter| {
        painter.markdown_layout(blocks, area.width)
    });
    document
        .shift_wide_blocks(|block| text_preview.wide_scrolls.drawn_left(block, now).round() as f32);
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

    /// Место в документе под точкой окна `at`.
    pub(super) fn position_at(&self, at: Point, views: &ViewReader) -> Option<MarkdownPosition> {
        let local = self.local(at);

        with_measuring_pen(views.style(), views.fonts(), |painter| {
            self.document.position_at(local, self.shift, painter)
        })
    }

    fn spot_at(&self, at: Point, views: &ViewReader) -> DocumentSpot {
        let local = self.local(at);

        with_measuring_pen(views.style(), views.fonts(), |painter| {
            self.document.hit_at(local, self.shift, painter)
        })
    }

    /// Широкий блок под точкой окна `at`.
    pub(super) fn wide_block_at(&self, at: Point) -> Option<&WideBlock> {
        self.document.wide_block_at(self.local(at), self.shift)
    }

    /// Полоса прокрутки широкого блока в окне.
    fn bar_rect(&self, wide_block: &WideBlock) -> Rect {
        let (left, top, width, height) = wide_block.bar_rect(self.shift);

        Rect::new(
            self.rect.x + left as f64,
            self.rect.y + f64::from(top),
            width as f64,
            height as f64,
        )
    }

    /// Точка окна `at` от левого края полосы прокрутки блока.
    pub(super) fn bar_x(&self, wide_block: &WideBlock, at: Point) -> f64 {
        at.x - self.bar_rect(wide_block).x
    }

    /// Блок, полоса прокрутки которого лежит под точкой окна `at`.
    fn bar_at(
        &self,
        at: Point,
        wide_scrolls: &WideScrolls,
        (scale, now): (f32, Instant),
    ) -> Option<usize> {
        (self.document.wide_blocks().iter())
            .find(|wide_block| {
                self.bar_rect(wide_block).contains(at)
                    && wide_scrolls.thumb(wide_block, scale, now).is_some()
            })
            .map(WideBlock::first_block)
    }

    /// Адрес ссылки под точкой окна `at`.
    pub(super) fn link(&self, at: Point, views: &ViewReader) -> Option<String> {
        match self.spot_at(at, views) {
            DocumentSpot::Link(url) => Some(url),
            _ => None,
        }
    }
}

/// Что под точкой `at` предпросмотра `path`: граница, ссылка, текст, кнопка масштаба или картинка
/// SVG.
pub(super) fn hit_info(
    path: &PathBuf,
    text_preview: &TextPreview,
    (at, now): (Point, Instant),
    views: &ViewReader,
) -> HitInfo {
    let Some((rect, gap)) = preview_rect(path, views) else {
        return HitInfo::default();
    };
    let preview_hit = |spot, cursor_icon| HitInfo {
        spot: HitSpot::Preview(spot),
        cursor_icon,
        ..HitInfo::default()
    };
    // Границу можно взять на всей её высоте: это зазор перед панелью таблицы, а у остальных -
    // полоса в половину зазора.
    let grab_width = match gap {
        0 => f64::from(SPACE * views.style().scale.ui) / 2.0,
        gap => gap as f64,
    };
    if at.x - rect.x < grab_width {
        return preview_hit(PreviewSpot::Grip, CursorIcon::EwResize);
    }
    if !rect.contains(at) {
        let pass_through = PassThrough {
            press: true,
            hover: true,
            wheel: true,
            ..PassThrough::default()
        };
        return HitInfo {
            passes_through: pass_through,
            ..HitInfo::default()
        };
    }
    match &text_preview.parsed_content {
        Some(PreviewContent::Markdown(_)) => {
            let Some(layout) = markdown_layout(path, text_preview, (views, now)) else {
                return HitInfo::default();
            };
            let scale_and_time = (views.style().scale.ui, now);
            if let Some(block) = layout.bar_at(at, &text_preview.wide_scrolls, scale_and_time) {
                return HitInfo {
                    click_group: (usize::MAX, usize::MAX),
                    keeps_focus: true,
                    ..preview_hit(PreviewSpot::Scrollbar(block), CursorIcon::Pointer)
                };
            }
            let click_group = layout
                .position_at(at, views)
                .map_or((0, 0), |it| (it.block, it.offset));
            let (spot, cursor_icon) = match layout.spot_at(at, views) {
                DocumentSpot::Link(_) => (PreviewSpot::Link, CursorIcon::Pointer),
                DocumentSpot::Text => (PreviewSpot::Text, CursorIcon::Text),
                DocumentSpot::Nothing => (PreviewSpot::Text, CursorIcon::Default),
            };

            HitInfo {
                click_group,
                ..preview_hit(spot, cursor_icon)
            }
        }
        Some(PreviewContent::Svg(svg)) => {
            let Some(picture) = &svg.picture else {
                return HitInfo::default();
            };
            let size = (rect.width as usize, rect.height as usize);
            let zoom = zoom_in(picture, text_preview.zoom, size).scale;
            let point = (at.x - rect.x, at.y - rect.y);
            let (_, button_rects) = with_measuring_pen(views.style(), views.fonts(), |painter| {
                painter.zoom_button_rects(size)
            });
            match button_rects
                .into_iter()
                .find(|(_, rect)| rect.contains(point))
            {
                Some((button, _)) if is_zoom_disabled(button, zoom) => HitInfo::default(),
                Some((button, _)) => preview_hit(PreviewSpot::Zoom(button), CursorIcon::Pointer),
                None => preview_hit(PreviewSpot::Picture, CursorIcon::Grab),
            }
        }
        _ => HitInfo::default(),
    }
}

/// Рисует предпросмотр `path`: таблицу, SVG или Markdown с выделением `selection`. Пока содержимое
/// не разобрано, предпросмотр пуст.
pub(super) fn paint(
    path: &PathBuf,
    (text_preview, selection): (&TextPreview, Option<(MarkdownPosition, MarkdownPosition)>),
    now: Instant,
    (style, views): (&UiStyle, &ViewReader),
    out: &mut DrawList,
) {
    let Some((rect, gap)) = preview_rect(path, views) else {
        return;
    };
    let rect_with_gap = rect.area();
    let content_rect = draw::PixelRect {
        left: rect_with_gap.left + gap,
        width: rect_with_gap.width.saturating_sub(gap),
        ..rect_with_gap
    };
    let size = (content_rect.width, content_rect.height);
    let painter = &mut Painter {
        out,
        style,
        fonts: views.fonts(),
    };
    match &text_preview.parsed_content {
        Some(PreviewContent::Table(shape)) => {
            let (Some(text), Some(viewport), Some(caret)) = (
                views.read::<Text>(path),
                views.read::<Viewport>(path),
                views.read::<Caret>(path),
            ) else {
                return;
            };
            let snapshot = &text.snapshot;
            let line = |index: usize| snapshot.line(index);
            let first_visible_row = viewport.top.floor() as usize;
            let line_of_row = |row: usize| first_line(&viewport.rows, first_visible_row, row);
            let table = TableText {
                shape,
                lines: snapshot.line_count(),
                line: &line,
                rows: viewport.total,
                first: &line_of_row,
                position: (caret.position.line, caret.position.column),
                top: table_top(viewport, table_page_rows(size.1, style.scale.ui)),
            };
            painter.part(content_rect, |painter| painter.table(size, &table));
        }
        Some(PreviewContent::Svg(svg)) => {
            let hovered = match views.hovered_spot(&preview_area(path.clone())) {
                Some(HitSpot::Preview(PreviewSpot::Zoom(button))) => Some(ViewerSpot::Zoom(button)),
                _ => None,
            };
            let image = svg.picture.as_ref().map(|picture| ImageView {
                picture,
                zoom: zoom_in(picture, text_preview.zoom, size),
                frame: 0,
                video: false,
            });
            let error = svg.error.as_deref();
            painter.part(content_rect, |painter| {
                painter.svg(size, (image, error), hovered)
            });
        }
        content => {
            let layout = markdown_layout(path, text_preview, (views, now));
            let empty_document;
            let (document, shift) = match &layout {
                Some(layout) if matches!(content, Some(PreviewContent::Markdown(_))) => {
                    (&layout.document, layout.shift)
                }
                _ => {
                    empty_document = Document::default();
                    (&empty_document, 0.0)
                }
            };
            painter.viewport(content_rect, |painter| {
                painter.markdown(size, document, shift, selection);
                paint_scrollbars(painter, document, shift, (&text_preview.wide_scrolls, now));
            });
        }
    }
}

/// Рисует полосы прокрутки широких блоков документа, прокрученного на `shift`. Полоса, верх которой
/// ушёл за край предпросмотра, не рисуется.
fn paint_scrollbars(
    painter: &mut Painter,
    document: &Document,
    shift: f32,
    (wide_scrolls, now): (&WideScrolls, Instant),
) {
    for wide_block in document.wide_blocks() {
        let alpha = wide_scrolls.bar_alpha(wide_block.first_block(), now);
        let thumb = wide_scrolls.thumb(wide_block, painter.style.scale.ui, now);
        let (left, top, width, height) = wide_block.bar_rect(shift);
        let (Some(thumb), Ok(top), true) = (thumb, usize::try_from(top), alpha > 0) else {
            continue;
        };
        let bar_rect = draw::PixelRect {
            left,
            top,
            width,
            height,
        };
        let axis = ScrollbarAxis::Horizontal;
        painter.part(bar_rect, |painter| {
            scrollbar::paint(
                painter.out,
                painter.style,
                axis,
                (width, height),
                thumb,
                alpha,
            );
        });
    }
}

/// Какая строка текста начинается в ряду `row`. Считается по видимым рядам `rows`, первый из
/// которых - `first_visible_row`. Ограничение: ниже видимых рядов считается, что строка занимает
/// один ряд, без переноса и свёрток. Если таблица с крупным кодом станет выше текста, ряды нужно
/// брать у `Texts`.
fn first_line(
    rows: &[crate::texts::view::Row],
    first_visible_row: usize,
    row: usize,
) -> Option<usize> {
    let index = row.checked_sub(first_visible_row)?;
    if let Some(visible_row) = rows.get(index) {
        return (visible_row.row_in_line == 0).then_some(visible_row.line);
    }
    let last_row = rows.last()?;

    Some(last_row.line + (index - (rows.len() - 1)))
}
