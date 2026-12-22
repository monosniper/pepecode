//! Геометрия окна: граница окна для изменения размера, имя проекта и меню заголовка, фон вокруг
//! панелей.

use super::*;

/// Границы зазоров `WindowLayoutView::dividers`.
pub(super) const DIVIDERS: [HitSpot; 2] = [HitSpot::PanelDivider, HitSpot::PaneDivider];

/// Граница окна под точкой; у развёрнутого границы нет. Углы - поверх сторон.
pub(super) fn resize_direction_at(at: Point, views: &ViewReader) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let window = views.read::<Window>(&()).filter(|it| !it.maximized)?;
    let band = RESIZE_BORDER_WIDTH * views.style().scale.ui;
    let (wide, tall) = (f64::from(band), f64::from(band.ceil()));
    let (west, east) = (at.x < wide, at.x >= window.width - wide);
    let (north, south) = (at.y < tall, at.y >= window.height - tall);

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

/// Имя открытого проекта.
pub(super) fn project_name(views: &ViewReader) -> String {
    let name = views.read::<Project>(&()).and_then(|root| root.file_name());

    name.map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Точка окна под кнопкой проекта в заголовке: там встаёт меню проекта.
pub(super) fn project_menu_point(views: &ViewReader) -> Option<Point> {
    let name = project_name(views);
    let head = title_bar(&name, views)?;
    let [(left, _), _] = head.project_button_edges();
    let (_, place) = views.place(&WINDOW_BACKGROUND)?;

    Some(Point {
        x: place.rect.x + f64::from(left),
        y: place.rect.y + place.rect.height,
    })
}

/// Заголовок с именем проекта `project`; окна нет - нет и его.
pub(super) fn title_bar<'a>(project: &'a str, views: &ViewReader<'a>) -> Option<TitleBar<'a>> {
    let (_, place) = views.place(&WINDOW_BACKGROUND)?;
    let branch = views
        .read::<BranchLabel>(&())
        .filter(|_| !project.is_empty());

    Some(TitleBar {
        heading: Heading {
            project,
            branch: branch.map_or("", |it| it.branch.as_str()),
            checkout: branch.is_none_or(|it| !it.review),
        },
        maximized: views.read::<Window>(&())?.maximized,
        area: place.rect.area(),
        style: views.style(),
        fonts: views.fonts(),
    })
}

/// Страницы панелей редактора: по странице на панель.
/// Полосы окна `width` на `height` вне страниц `pages`: края, верх и высота; каждая точка окна -
/// в одной полосе или на одной странице.
pub(super) fn areas_around_panes(
    pages: &[draw::PixelRect],
    (width, height): (usize, usize),
) -> Vec<((f32, f32), usize, usize)> {
    let mut rows: Vec<usize> = pages
        .iter()
        .flat_map(|page| [page.top, page.top + page.height])
        .chain([0, height])
        .map(|row| row.min(height))
        .collect();
    rows.sort_unstable();
    rows.dedup();
    let mut out = Vec::new();
    for band in rows.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let mut covering: Vec<&draw::PixelRect> = (pages.iter())
            .filter(|page| page.top <= top && bottom <= page.top + page.height)
            .collect();
        covering.sort_by_key(|page| page.left);
        let mut from = 0;
        for page in covering {
            if page.left > from {
                out.push(((from as f32, page.left as f32), top, bottom - top));
            }
            from = from.max(page.right());
        }
        if from < width {
            out.push(((from as f32, width as f32), top, bottom - top));
        }
    }

    out
}

pub(super) fn pages(views: &ViewReader) -> Vec<draw::PixelRect> {
    let panes = views.read::<PaneRects>(&());

    panes.map_or_else(Vec::new, |panes| panes.pages().collect())
}
