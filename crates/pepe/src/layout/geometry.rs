//! Геометрия окна: его граница, имя проекта и меню в заголовке, фон вокруг страниц панелей.

use super::*;

/// Какая граница у каждого зазора из `WindowLayoutView::dividers`.
pub(super) const DIVIDERS: [HitSpot; 2] = [HitSpot::PanelDivider, HitSpot::PaneDivider];

/// Какая граница окна под точкой; у развёрнутого окна границ нет. Углы важнее сторон.
pub(super) fn resize_direction_at(at: Point, views: &ViewReader) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let window = views
        .read::<Window>(&())
        .filter(|window| !window.maximized)?;
    let border_width = RESIZE_BORDER_WIDTH * views.style().scale.ui;
    let (side_width, top_height) = (f64::from(border_width), f64::from(border_width.ceil()));
    let (west, east) = (at.x < side_width, at.x >= window.width - side_width);
    let (north, south) = (at.y < top_height, at.y >= window.height - top_height);

    Some(match (north, south, west, east) {
        (_, true, _, true) => SouthEast,
        (_, true, true, _) => SouthWest,
        (true, _, _, true) => NorthEast,
        (true, _, true, _) => NorthWest,
        (_, _, _, true) => East,
        (_, _, true, _) => West,
        (_, true, ..) => South,
        (true, ..) => North,
        _ => return None,
    })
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

/// Страницы панелей редактора: по одной на панель.
pub(super) fn pages(views: &ViewReader) -> Vec<draw::PixelRect> {
    let panes = views.read::<PaneRects>(&());

    panes.map_or_else(Vec::new, |panes| panes.pages().collect())
}
