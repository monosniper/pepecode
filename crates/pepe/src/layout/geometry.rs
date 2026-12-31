//! Геометрия окна: его граница, имя проекта и меню в заголовке, фон вокруг страниц панелей.

use pepe_lib::editor::split_tree::Axis;

use super::*;
use crate::widget::floating::{RESIZE_BORDER_WIDTH, edge_at};

/// Границы, которые тянут: место под указателем, зазор и куда он тянется.
pub(super) fn dividers(views: &ViewReader) -> Vec<(HitSpot, draw::PixelRect, Axis)> {
    let panel_gap = views
        .read::<WindowLayout>(&())
        .and_then(|window_layout| window_layout.panel_divider);
    let panel_divider = panel_gap.map(|gap| (HitSpot::PanelDivider, gap, Axis::Across));
    let places = views.read::<SplitLayout>(&());
    let pane_dividers = places.into_iter().flat_map(|places| &places.dividers);
    let pane_dividers = pane_dividers.map(|divider| {
        let spot = HitSpot::PaneDivider(divider.pane_after);

        (spot, divider.gap, divider.axis)
    });

    panel_divider.into_iter().chain(pane_dividers).collect()
}

/// Какая граница окна под точкой; у развёрнутого окна границ нет.
pub(super) fn resize_direction_at(at: Point, views: &ViewReader) -> Option<ResizeDirection> {
    let window = views
        .read::<Window>(&())
        .filter(|window| !window.maximized)?;
    let border_width = RESIZE_BORDER_WIDTH * views.style().scale.ui;

    edge_at(at, (0.0, 0.0, window.width, window.height), border_width)
}

/// Точка окна под кнопкой проекта в заголовке: там открывается меню проекта.
pub(super) fn project_menu_point(views: &ViewReader) -> Option<Point> {
    let texts = HeadingTexts::new(views);
    let title = title_bar(&texts, views)?;
    let [(left, _), ..] = title.button_edges();
    let (_, place) = views.place(&WINDOW_BACKGROUND)?;

    Some(Point {
        x: place.rect.x + f64::from(left),
        y: place.rect.y + place.rect.height,
    })
}

/// Заголовок с надписями `texts`; `None`, пока нет окна.
pub(super) fn title_bar<'a>(
    texts: &'a HeadingTexts,
    views: &ViewReader<'a>,
) -> Option<TitleBar<'a>> {
    let (_, place) = views.place(&WINDOW_BACKGROUND)?;

    Some(TitleBar {
        heading: texts.heading(),
        maximized: views.read::<Window>(&())?.maximized,
        area: place.rect.area(),
        style: views.style(),
        fonts: views.fonts(),
    })
}

/// Место кнопки "Обновить MR" в окне.
pub(super) fn refresh_button_rect(title: &TitleBar) -> Rect {
    let [.., (left, right)] = title.button_edges();
    let height = title.area.height;
    let (top, button_height) = TitleBarLayout::button(height, title.style.scale.ui);

    Rect::new(
        title.area.left as f64 + f64::from(left),
        title.area.top as f64 + f64::from(top),
        f64::from(right - left),
        button_height as f64,
    )
}

/// Прямоугольники окна `width` на `height`, не занятые страницами `pages`: левый и правый край,
/// верх и высота. Каждая точка окна лежит либо в одном из них, либо на одной странице.
pub(super) fn areas_around_panes(
    pages: &[draw::PixelRect],
    (width, height): (usize, usize),
) -> Vec<((f32, f32), usize, usize)> {
    let mut row_edges: Vec<usize> = pages
        .iter()
        .flat_map(|page| [page.top, page.top + page.height])
        .chain([0, height])
        .map(|row_edge| row_edge.min(height))
        .collect();
    row_edges.sort_unstable();
    row_edges.dedup();
    let mut areas = Vec::new();
    for band in row_edges.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let mut pages_in_band: Vec<&draw::PixelRect> = (pages.iter())
            .filter(|page| page.top <= top && bottom <= page.top + page.height)
            .collect();
        pages_in_band.sort_by_key(|page| page.left);
        let mut free_left = 0;
        for page in pages_in_band {
            if page.left > free_left {
                areas.push(((free_left as f32, page.left as f32), top, bottom - top));
            }
            free_left = free_left.max(page.right());
        }
        if free_left < width {
            areas.push(((free_left as f32, width as f32), top, bottom - top));
        }
    }

    areas
}

/// Страницы видимых панелей редактора: по одной на панель.
pub(super) fn pages(views: &ViewReader) -> Vec<draw::PixelRect> {
    let panes = views.read::<PaneRects>(&());

    panes.map_or_else(Vec::new, |panes| {
        panes.pages().filter(|page| !page.is_empty()).collect()
    })
}
