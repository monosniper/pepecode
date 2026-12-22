//! Ряды вкладок: сами вкладки, значок закрытия или точка правок, перетаскиваемая вкладка.

use std::path::Path;

use super::Painter;
use crate::draw::{
    FILL_HOVER, Face, FloatingShape, Icon, Item, NameColors, PixelRect, Rect, Size, canvas::blend,
    layout::SPACE, name_color, parts::files::tree::GAP,
};

/// Вкладка на своём месте в полосе.
#[derive(Clone, Copy, Debug)]
pub struct Tab<'a> {
    /// Имя файла.
    pub name: &'a str,
    pub rect: Rect,
    /// Есть несохранённые правки.
    pub dirty: bool,
    /// Файл не из проекта.
    pub outside: bool,
    /// Путь файла и чем красить имена; без них - только чужой проекту файл.
    pub tint: Option<(&'a Path, NameColors<'a>)>,
    /// Замечания к файлу: есть ли среди них ошибка.
    pub problem_is_error: Option<bool>,
    /// Показана в своей панели.
    pub shown: bool,
    /// Под указателем.
    pub hovered: bool,
    /// Указатель на значке закрытия.
    pub close_hovered: bool,
}

/// Место значка закрытия вкладки `rect`: оно нажимается целиком, до её правого края.
pub fn tab_cross(rect: Rect, ui: f32) -> Rect {
    let left = rect.right() - (CLOSE + TAB_RIGHT) * ui;

    Rect {
        left,
        width: rect.right() - left,
        ..rect
    }
}

impl Painter<'_> {
    /// Полоса `rect` с вкладками `tabs`: показанная - на цвете страницы панели с чертой над ней,
    /// яркой, пока фокус у редактора (`focused`); в нижнем ряду она срастается со страницей.
    pub fn tabs(&mut self, rect: PixelRect, tabs: &[Tab], focused: bool) {
        let (style, height) = (self.style, rect.height as i32);
        let theme = &style.theme;
        self.out
            .fill((0.0, rect.width as f32), 0, rect.height, theme.chrome);
        let mut sheet = None;
        for tab in tabs {
            let Rect {
                top, height: tall, ..
            } = tab.rect;
            let edges = (tab.rect.left, tab.rect.right());
            // Нижний видимый ряд: скругление только сверху, низ уходит за край полосы.
            let low = top + tall as i32 >= height;
            let mut under = |radius: f32, color| {
                let radius = self.scaled(radius);
                let reach = if low { tall + radius as usize } else { tall };
                self.out.round(edges, (top, reach), radius, color);
            };
            let color = if tab.shown {
                under(if low { 10.0 } else { 6.0 }, theme.background);
                sheet = Some((edges, top, low));

                theme.text
            } else if tab.hovered {
                under(6.0, style.on_chrome(FILL_HOVER));

                theme.text
            } else {
                theme.muted
            };
            self.tab_label(*tab, color);
        }
        let Some(((left, right), top, low)) = sheet else {
            return;
        };
        if low {
            let radius = self.scaled(6.0);
            let bottom = height as f32 - radius;
            for (x, across) in [(left - radius, 1.0), (right + radius, -1.0)] {
                self.out.push(Item::Fillet {
                    center: (x, bottom),
                    radius,
                    toward: (across, 1.0),
                    color: theme.background,
                });
            }
        }
        let line = if focused { theme.accent } else { theme.dim };
        let inset = self.scaled(8.0);
        let thick = style.scale.size(2.0);
        self.out
            .fill((left + inset, right - inset), top, thick, line);
    }

    /// Перетаскиваемая вкладка: над всем окном, с тенью.
    pub fn tab_ghost(&mut self, tab: Tab) {
        let theme = &self.style.theme;
        let Rect { top, height, .. } = tab.rect;
        let edges = (tab.rect.left, tab.rect.right());
        let shape = FloatingShape::Popup;
        self.out.push(Item::Shadow {
            edges,
            top,
            height,
            shape,
        });
        let radius = self.scaled(shape.radius());
        self.out
            .round(edges, (top, height), radius, theme.background);
        self.tab_label(tab, theme.text);
    }

    /// Имя вкладки с точкой правок или значком закрытия.
    fn tab_label(&mut self, tab: Tab, color: u32) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let Rect {
            left, top, height, ..
        } = tab.rect;
        let close = tab_cross(tab.rect, scale.ui).left;
        let wide = self.scaled(CLOSE);
        if tab.close_hovered {
            let side = scale.size(CLOSE);
            let top = top + (height as i32 - side as i32) / 2;
            let edges = (close, close + wide);
            self.out
                .round(edges, (top, side), self.scaled(4.0), theme.active);
        }
        let (x, y) = (close + wide / 2.0, top as f32 + height as f32 / 2.0);
        if tab.dirty && !tab.hovered {
            let side = scale.size(5.0);
            let half = side as f32 / 2.0;
            let top = (y - half).round() as i32;
            self.out
                .round((x - half, x + half), (top, side), half, theme.muted);
        } else if tab.shown || tab.hovered {
            let color = if tab.close_hovered {
                theme.text
            } else {
                theme.dim
            };
            let half = scale.icon(Size::S12) / 2.0;
            let at = (x - half, (y - half).round() as i32);
            self.out.icon(Icon::X, Size::S12, at, color);
        }
        let (icon, tint) = self.file_icon(tab.name, theme.dim);
        let left = left + self.scaled(TAB_LEFT);
        self.icon(icon, Size::S16, (left, top, height), tint);
        let left = left + scale.icon(Size::S16) + self.scaled(GAP);
        let color = match tab.tint {
            Some((path, names)) => name_color(theme, names, (path, false), color),
            None if tab.outside => blend(color, theme.foreign, 170),
            None => color,
        };
        let at = (left, scale.centered(Face::Body, top, height));
        let named = self.write(Face::Body, tab.name, at, color);
        // Имя файла с замечаниями подчёркнуто волной.
        if let Some(error) = tab.problem_is_error {
            let bottom = at.1 + scale.line(Face::Body) as i32;
            self.wave((left, left + named), bottom, error);
        }
    }
}

/// Отступ над верхним рядом вкладок.
const TABS_TOP: f32 = 6.0;

/// Наибольшее число рядов вкладок на экране.
pub const TAB_ROWS: usize = 3;
/// Вкладка при масштабе 1: высота (стоит на нижней кромке ряда высотой `size-head`), отступы
/// слева и справа, место значка закрытия; между значком типа, именем и значком закрытия -
/// `GAP`.
pub(crate) const TAB: f32 = 30.0;
pub(crate) const TAB_LEFT: f32 = 12.0;
pub(crate) const TAB_RIGHT: f32 = 4.0;
pub(crate) const CLOSE: f32 = 18.0;

/// Высота рядов вкладок: над верхним рядом отступ, ряды стоят вплотную.
pub(in crate::draw) fn tabs_height(scale: f32, rows: usize) -> usize {
    crate::draw::geom::scaled(TABS_TOP, scale) + rows * crate::draw::geom::scaled(TAB, scale)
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

/// Ширина вкладки с именем файла шириной `name`: отступы, значок типа,
/// место значка закрытия.
pub fn tab_width(name: f32, scale: f32) -> f32 {
    name + (TAB_LEFT + 2.0 * GAP + CLOSE + TAB_RIGHT) * scale + Size::S16.width(scale)
}

/// Места вкладок шириной `sizes` (`tab_width`) в полосе шириной `width` пикселей, от её левого
/// края: ряд, левый и правый край. Вкладки заполняют ряды по порядку, ряды не переставляются.
pub fn tab_rects(scale: f32, sizes: &[f32], width: usize) -> Vec<(usize, f32, f32)> {
    let all = tab_rects_while_dragging(scale, sizes, width, (None, None));

    all.into_iter().flatten().collect()
}

/// Места вкладок, как у `tab_rects`, когда перетаскиваемая вкладка `dragged` вынута (её места
/// нет), а перед вкладкой `gap.0` (число вкладок - в конце) открыто место шириной `gap.1`.
fn tab_rects_while_dragging(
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

/// Сдвиг каждой вкладки по горизонтали и вертикали во время перетаскивания: от места из
/// `tab_rects` к месту в рядах, где перетаскиваемая вкладка этой полосы `dragged` вынута, а перед
/// вкладкой `gap.0` (число вкладок - в конце) открыто место шириной `gap.1`. Вкладки, не
/// влезающие в ряд, переносятся на следующий.
pub fn tab_spread(
    scale: f32,
    sizes: &[f32],
    width: usize,
    dragged: Option<usize>,
    gap: Option<(usize, f32)>,
) -> Vec<(f32, f32)> {
    let shown = tab_rects(scale, sizes, width);
    let moved = tab_rects_while_dragging(scale, sizes, width, (dragged, gap));
    let tab = crate::draw::geom::scaled(TAB, scale) as f32;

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
/// конец). `dragged` - перетаскиваемая вкладка этой полосы: места считаются по рядам без неё,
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
        top + below as usize / crate::draw::geom::scaled(TAB, scale),
    );
    let placed = tab_rects_while_dragging(scale, sizes, width, (dragged, None));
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
