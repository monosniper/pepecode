//! Вкладки: ряды, место броска вкладки, раскладка соседей при протяжке (`tab_spread`),
//! призрак вкладки.

use crate::draw::base::{editor::layout::SPACE, files::tree::GAP, kit::Size};

/// Отступ над верхним рядом вкладок.
const TABS_TOP: f32 = 6.0;

/// Наибольшее число рядов вкладок на экране.
pub const TAB_ROWS: usize = 3;
/// Вкладка при масштабе 1: высота (стоит на нижней кромке ряда высотой `size-head`), отступы
/// слева и справа, место знака закрытия; между значком типа, именем и знаком закрытия - `GAP`.
pub(crate) const TAB: f32 = 30.0;
pub(crate) const TAB_LEFT: f32 = 12.0;
pub(crate) const TAB_RIGHT: f32 = 4.0;
pub(crate) const CLOSE: f32 = 18.0;

/// Высота рядов вкладок: над верхним рядом отступ, ряды стоят вплотную.
pub(in crate::draw::base) fn tabs_height(scale: f32, rows: usize) -> usize {
    crate::draw::base::size(TABS_TOP, scale) + rows * crate::draw::base::size(TAB, scale)
}

/// Ряд, левый и правый край каждого места шириной из `sizes` в полосе шириной `width`
/// пикселей с промежутком `gap` между местами: место, не поместившееся в ряд, начинает
/// следующий.
fn wrap(sizes: &[f32], width: f32, gap: f32) -> Vec<(usize, f32, f32)> {
    let (mut row, mut left) = (0, 0.0);

    (sizes.iter())
        .map(|&size| {
            if left > 0.0 && left + size > width {
                (row, left) = (row + 1, 0.0);
            }
            left += size + gap;

            (row, left - size - gap, left - gap)
        })
        .collect()
}

/// Верх видимого ряда `row` от верха полосы вкладок.
pub fn tab_row_top(row: usize, scale: f32) -> usize {
    tabs_height(scale, row)
}

/// Ширина вкладки с именем файла шириной `name` (`Painter::text_width`): отступы, значок типа,
/// место знака закрытия.
pub fn tab_width(name: f32, scale: f32) -> f32 {
    name + (TAB_LEFT + 2.0 * GAP + CLOSE + TAB_RIGHT) * scale + Size::S16.width(scale)
}

/// Места вкладок шириной `sizes` (`tab_width`) в полосе шириной `width` пикселей, от её левого
/// края: ряд, левый и правый край. Вкладки заполняют ряды по порядку, ряды не переставляются.
pub fn tab_places(scale: f32, sizes: &[f32], width: usize) -> Vec<(usize, f32, f32)> {
    let all = laid(scale, sizes, width, (None, None));

    all.into_iter().flatten().collect()
}

/// Места вкладок, как у `tab_places`, когда протянутая вкладка `dragged` вынута (её места
/// нет), а перед вкладкой `gap.0` (число вкладок - в конце) открыто место шириной `gap.1`.
fn laid(
    scale: f32,
    sizes: &[f32],
    width: usize,
    (dragged, gap): (Option<usize>, Option<(usize, f32)>),
) -> Vec<Option<(usize, f32, f32)>> {
    let pad = SPACE * scale;
    // Номер вкладки каждого места; `None` - открытое место.
    let mut order: Vec<_> = (0..sizes.len())
        .filter(|&index| Some(index) != dragged)
        .map(Some)
        .collect();
    if let Some((slot, _)) = gap {
        let at = (order.iter())
            .position(|index| index.is_some_and(|index| index >= slot))
            .unwrap_or(order.len());
        order.insert(at, None);
    }
    let widths: Vec<_> = (order.iter())
        .map(|index| index.map_or_else(|| gap.map_or(0.0, |gap| gap.1), |index| sizes[index]))
        .collect();
    let moved = wrap(&widths, width as f32 - 2.0 * pad, scale);
    let mut placed = vec![None; sizes.len()];
    for (index, (at, left, right)) in order.into_iter().zip(moved) {
        if let Some(index) = index {
            placed[index] = Some((at, left + pad, right + pad));
        }
    }

    placed
}

/// Сдвиг каждой вкладки по горизонтали и вертикали во время протяжки: от места из
/// `tab_places` к месту в рядах, где протянутая вкладка этой полосы `dragged` вынута, а перед
/// вкладкой `gap.0` (число вкладок - в конце) открыто место шириной `gap.1`. Вкладки, не
/// влезающие в ряд, переносятся на следующий.
pub fn tab_spread(
    scale: f32,
    sizes: &[f32],
    width: usize,
    dragged: Option<usize>,
    gap: Option<(usize, f32)>,
) -> Vec<(f32, f32)> {
    let shown = tab_places(scale, sizes, width);
    let moved = laid(scale, sizes, width, (dragged, gap));
    let tab = crate::draw::base::size(TAB, scale) as f32;

    (shown.iter().zip(moved))
        .map(|(&(row, left, _), to)| {
            to.map_or((0.0, 0.0), |(to, at, _)| {
                (at - left, (to as f32 - row as f32) * tab)
            })
        })
        .collect()
}

/// Место броска вкладки в точке (`x`, `y`) полосы шириной `width`, верхний видимый ряд
/// которой - `top`: номер вкладки, перед которой встанет брошенная (число вкладок - в
/// конец). `dragged` - протягиваемая вкладка этой полосы: места считаются по рядам без неё,
/// как в `tab_spread`.
pub fn tab_slot(
    (x, y): (f64, f64),
    scale: f32,
    sizes: &[f32],
    (width, top): (usize, usize),
    dragged: Option<usize>,
) -> usize {
    let below = (y - f64::from(TABS_TOP * scale)).max(0.0);
    let (x, row) = (
        x as f32,
        top + below as usize / crate::draw::base::size(TAB, scale),
    );
    let placed = laid(scale, sizes, width, (dragged, None));
    let in_row: Vec<_> = (placed.iter().enumerate())
        .filter_map(|(index, place)| Some((index, place.filter(|place| place.0 == row)?)))
        .collect();
    let before = (in_row.iter()).find(|(_, (_, left, right))| x < (left + right) / 2.0);
    match (before, in_row.last()) {
        (Some(&(index, _)), _) => index,
        (None, Some(&(index, _))) => index + 1,
        (None, None) => sizes.len(),
    }
}
