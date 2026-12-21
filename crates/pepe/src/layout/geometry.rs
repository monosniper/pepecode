//! Геометрия окна: граница окна для изменения размера, имя проекта и меню заголовка, фон вокруг
//! панелей.

use super::*;

/// Границы зазоров `RoomsView::gaps`.
pub(super) const DIVIDERS: [InputSource; 2] = [InputSource::DragHandle, InputSource::PaneDivider];

/// Граница окна под точкой; у развёрнутого границы нет. Углы - поверх сторон.
pub(super) fn resize_direction_at(at: Point, seen: &ViewReader) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let window = seen.read::<Window>(&()).filter(|it| !it.maximized)?;
    let band = RESIZE_BORDER_WIDTH * seen.look().scale.ui;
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
pub(super) fn project_name(seen: &ViewReader) -> String {
    let name = seen.read::<Project>(&()).and_then(|root| root.file_name());

    name.map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Точка окна под кнопкой проекта в заголовке: там встаёт меню проекта.
pub(super) fn project_menu_point(seen: &ViewReader) -> Option<Point> {
    let name = project_name(seen);
    let head = title_bar(&name, seen)?;
    let [(left, _), _] = head.button_places();
    let (_, place) = seen.place(&FRAME)?;

    Some(Point {
        x: place.rect.x + f64::from(left),
        y: place.rect.y + place.rect.height,
    })
}

/// Заголовок с именем проекта `project`; окна нет - нет и его.
pub(super) fn title_bar<'a>(project: &'a str, seen: &ViewReader<'a>) -> Option<TitleBar<'a>> {
    let (_, place) = seen.place(&FRAME)?;
    let branch = seen
        .read::<BranchLabel>(&())
        .filter(|_| !project.is_empty());

    Some(TitleBar {
        heading: Heading {
            project,
            branch: branch.map_or("", |it| it.branch.as_str()),
            checkout: branch.is_none_or(|it| !it.review),
        },
        maximized: seen.read::<Window>(&())?.maximized,
        area: place.rect.area(),
        look: seen.look(),
        fonts: seen.fonts(),
    })
}

/// Страницы панелей редактора: по странице на панель.
/// Полосы окна `width` на `height` вне страниц `sheets`: края, верх и высота; каждая точка окна -
/// в одной полосе или на одной странице.
pub(super) fn areas_around_panes(
    sheets: &[draw::Area],
    (width, height): (usize, usize),
) -> Vec<((f32, f32), usize, usize)> {
    let mut rows: Vec<usize> = sheets
        .iter()
        .flat_map(|sheet| [sheet.top, sheet.top + sheet.height])
        .chain([0, height])
        .map(|row| row.min(height))
        .collect();
    rows.sort_unstable();
    rows.dedup();
    let mut out = Vec::new();
    for band in rows.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let mut covering: Vec<&draw::Area> = (sheets.iter())
            .filter(|sheet| sheet.top <= top && bottom <= sheet.top + sheet.height)
            .collect();
        covering.sort_by_key(|sheet| sheet.left);
        let mut from = 0;
        for sheet in covering {
            if sheet.left > from {
                out.push(((from as f32, sheet.left as f32), top, bottom - top));
            }
            from = from.max(sheet.right());
        }
        if from < width {
            out.push(((from as f32, width as f32), top, bottom - top));
        }
    }

    out
}

pub(super) fn sheets(seen: &ViewReader) -> Vec<draw::Area> {
    let islands = seen.read::<PaneRects>(&());

    islands.map_or_else(Vec::new, |islands| islands.pages().collect())
}
