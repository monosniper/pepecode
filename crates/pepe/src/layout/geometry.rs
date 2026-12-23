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
        let spot = HitSpot::PaneDivider(divider.after);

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

pub(super) fn project_name(views: &ViewReader) -> String {
    let name = views.read::<Project>(&()).and_then(|root| root.file_name());

    name.map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Точка окна под кнопкой проекта в заголовке: там открывается меню проекта.
pub(super) fn project_menu_point(views: &ViewReader) -> Option<Point> {
    let name = project_name(views);
    let title = title_bar(&name, views)?;
    let [(left, _), _] = title.project_button_edges();
    let (_, place) = views.place(&WINDOW_BACKGROUND)?;

    Some(Point {
        x: place.rect.x + f64::from(left),
        y: place.rect.y + place.rect.height,
    })
}

/// Заголовок с именем проекта `project`; `None`, пока нет окна.
pub(super) fn title_bar<'a>(project: &'a str, views: &ViewReader<'a>) -> Option<TitleBar<'a>> {
    let (_, place) = views.place(&WINDOW_BACKGROUND)?;
    let branch = views
        .read::<BranchLabel>(&())
        .filter(|_| !project.is_empty());

    Some(TitleBar {
        heading: Heading {
            project,
            branch: branch.map_or("", |label| label.branch.as_str()),
            checkout: branch.is_none_or(|label| !label.review),
        },
        maximized: views.read::<Window>(&())?.maximized,
        area: place.rect.area(),
        style: views.style(),
        fonts: views.fonts(),
    })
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
