//! Ряды вкладок: рисует вкладки и ту, что перетаскивают, считает их места в рядах и куда вкладка
//! встанет, если её отпустить.

use std::path::Path;

use super::Painter;
use crate::draw::{
    FILL_HOVER, Face, FloatingShape, Icon, Item, NameColors, PixelRect, Rect, Size,
    geom::scaled,
    layout::SPACE,
    name_color,
    parts::files::tree::{GAP, foreign_color},
};

/// Вкладка на своём месте в рядах.
#[derive(Clone, Copy, Debug)]
pub struct Tab<'a> {
    pub name: &'a str,
    pub rect: Rect,
    /// Есть несохранённые правки.
    pub is_dirty: bool,
    /// Файл не из проекта.
    pub is_outside_project: bool,
    /// У вкладки нет файла: имя приглушено.
    pub is_untitled: bool,
    /// Путь файла и по чему выбирать цвет имени. Без них особым цветом выделен только файл не из
    /// проекта.
    pub tint: Option<(&'a Path, NameColors<'a>)>,
    /// Есть ли у файла замечания и есть ли среди них ошибка.
    pub problem_is_error: Option<bool>,
    /// Показана в своей панели.
    pub is_shown: bool,
    /// Под указателем.
    pub hovered: bool,
    /// Указатель на значке закрытия.
    pub close_hovered: bool,
}

/// Полоса вкладок: её ширина в пикселях и масштаб. В узкой панели, где видны не все ряды, по краям
/// стоят стрелки прокрутки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabStrip {
    pub scale: f32,
    pub width: usize,
    pub has_arrows: bool,
}

impl TabStrip {
    /// Отступ вкладок от краёв полосы.
    fn margin(self) -> f32 {
        let arrow = if self.has_arrows { TAB_ARROW } else { 0.0 };

        (SPACE + arrow) * self.scale
    }

    /// Ширина ряда вкладок. Вкладка шире ряда сжимается до него.
    pub fn row_width(self) -> f32 {
        (self.width as f32 - 2.0 * self.margin()).max(0.0)
    }

    /// Места стрелок в полосе высотой `height`: прокрутка назад и вперёд.
    pub fn arrows(self, height: usize) -> [Rect; 2] {
        let (top, width) = (scaled(TABS_TOP, self.scale), TAB_ARROW * self.scale);
        let rect = |left| Rect {
            left,
            top: top as i32,
            width,
            height: height.saturating_sub(top),
        };

        [rect(0.0), rect(self.width as f32 - width)]
    }
}

/// Стрелка у края полосы вкладок.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabArrow {
    pub rect: Rect,
    pub is_forward: bool,
    /// В эту сторону ещё есть ряды.
    pub is_enabled: bool,
    /// Под указателем.
    pub hovered: bool,
}

/// Место значка закрытия вкладки `rect`. Нажать можно всё место до правого края вкладки.
pub fn tab_cross(rect: Rect, ui: f32) -> Rect {
    let left = rect.right() - (CLOSE + TAB_RIGHT) * ui;

    Rect {
        left,
        width: rect.right() - left,
        ..rect
    }
}

impl Painter<'_> {
    /// Рисует в полосе `rect` вкладки `tabs`. Показанная - цвета страницы панели, над ней черта:
    /// яркая, пока фокус у редактора (`is_focused`). В нижнем ряду показанная вкладка сливается со
    /// страницей.
    pub fn tabs(&mut self, rect: PixelRect, tabs: &[Tab], is_focused: bool) {
        let (style, height) = (self.style, rect.height as i32);
        let theme = &style.theme;
        self.out
            .fill((0.0, rect.width as f32), 0, rect.height, theme.chrome);
        let mut shown_tab = None;
        for (index, tab) in tabs.iter().enumerate() {
            let Rect {
                top,
                height: tab_height,
                ..
            } = tab.rect;
            let edges = (tab.rect.left, tab.rect.right());
            // У вкладок нижнего видимого ряда скруглён только верх: низ уходит за край полосы.
            let is_bottom_row = top + tab_height as i32 >= height;
            let mut fill_tab = |radius: f32, color| {
                let radius = self.scaled(radius);
                let fill_height = if is_bottom_row {
                    tab_height + radius as usize
                } else {
                    tab_height
                };
                self.out.round(edges, (top, fill_height), radius, color);
            };
            let color = if tab.is_shown {
                fill_tab(if is_bottom_row { 10.0 } else { 6.0 }, theme.background);
                shown_tab = Some((edges, top, is_bottom_row));

                theme.text
            } else if tab.hovered {
                fill_tab(6.0, style.on_chrome(FILL_HOVER));

                theme.text
            } else {
                // Вкладки, которые меняются местами, проезжают друг над другом.
                if tabs[..index].iter().any(|it| it.rect.intersects(&tab.rect)) {
                    fill_tab(6.0, theme.chrome);
                }

                theme.muted
            };
            self.tab_label(*tab, color);
        }
        let Some(((left, right), top, is_bottom_row)) = shown_tab else {
            return;
        };
        if is_bottom_row {
            let radius = self.scaled(6.0);
            let bottom = height as f32 - radius;
            for (corner_x, direction) in [(left - radius, 1.0), (right + radius, -1.0)] {
                self.out.push(Item::Fillet {
                    center: (corner_x, bottom),
                    radius,
                    corner_direction: (direction, 1.0),
                    color: theme.background,
                });
            }
        }
        let line_color = if is_focused { theme.accent } else { theme.dim };
        let margin = self.scaled(8.0);
        let thickness = style.scale.size(2.0);
        self.out
            .fill((left + margin, right - margin), top, thickness, line_color);
    }

    /// Рисует стрелку прокрутки поверх вкладок полосы.
    pub fn tab_arrow(&mut self, arrow: TabArrow) {
        let theme = &self.style.theme;
        let Rect {
            left, top, height, ..
        } = arrow.rect;
        let edges = (left, arrow.rect.right());
        self.out.fill(edges, top, height, theme.chrome);
        if arrow.hovered && arrow.is_enabled {
            let color = self.style.on_chrome(FILL_HOVER);
            self.out
                .round(edges, (top, height), self.scaled(4.0), color);
        }
        let icon = match arrow.is_forward {
            true => Icon::ChevronRight,
            false => Icon::ChevronLeft,
        };
        let color = match (arrow.is_enabled, arrow.hovered) {
            (false, _) => theme.dim,
            (true, false) => theme.muted,
            (true, true) => theme.text,
        };
        let icon_left = left + (arrow.rect.width - self.style.scale.icon(Size::S12)) / 2.0;
        self.icon(icon, Size::S12, (icon_left, top, height), color);
    }

    /// Рисует перетаскиваемую вкладку: она стоит над всем окном и отбрасывает тень.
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

    /// Рисует имя вкладки и справа от него точку правок или значок закрытия.
    fn tab_label(&mut self, tab: Tab, color: u32) {
        let (theme, scale) = (&self.style.theme, self.style.scale);
        let Rect {
            left, top, height, ..
        } = tab.rect;
        let close_left = tab_cross(tab.rect, scale.ui).left;
        let close_width = self.scaled(CLOSE);
        if tab.close_hovered {
            let button_side = scale.size(CLOSE);
            let top = top + (height as i32 - button_side as i32) / 2;
            let edges = (close_left, close_left + close_width);
            self.out
                .round(edges, (top, button_side), self.scaled(4.0), theme.active);
        }
        let (center_x, center_y) = (
            close_left + close_width / 2.0,
            top as f32 + height as f32 / 2.0,
        );
        if tab.is_dirty && !tab.hovered {
            let dot_side = scale.size(5.0);
            let half = dot_side as f32 / 2.0;
            let top = (center_y - half).round() as i32;
            self.out.round(
                (center_x - half, center_x + half),
                (top, dot_side),
                half,
                theme.muted,
            );
        } else if tab.is_shown || tab.hovered {
            let color = if tab.close_hovered {
                theme.text
            } else {
                theme.dim
            };
            let half = scale.icon(Size::S12) / 2.0;
            let at = (center_x - half, (center_y - half).round() as i32);
            self.out.icon(Icon::X, Size::S12, at, color);
        }
        let (icon, tint) = self.file_icon(tab.name, theme.dim);
        let left = left + self.scaled(TAB_LEFT);
        self.icon(icon, Size::S16, (left, top, height), tint);
        let left = left + scale.icon(Size::S16) + self.scaled(GAP);
        let color = match tab.tint {
            Some((path, names)) => name_color(theme, names, (path, false), color),
            None if tab.is_untitled => theme.muted,
            None if tab.is_outside_project => foreign_color(theme, color),
            None => color,
        };
        let at = (left, scale.centered(Face::Body, top, height));
        // Полпикселя - на погрешность суммы, из которой сложена ширина вкладки.
        let max_width = close_left - self.scaled(GAP) - left + 0.5;
        let line = self.fonts.fit(Face::Body, tab.name, max_width, scale);
        self.out.text(&line, at, color);
        let name_width = line.width();
        // Имя файла с замечаниями подчёркнуто волной.
        if let Some(is_error) = tab.problem_is_error {
            let bottom = at.1 + scale.line(Face::Body) as i32;
            self.wave((left, left + name_width), bottom, is_error);
        }
    }
}

/// Отступ над верхним рядом вкладок.
const TABS_TOP: f32 = 6.0;

/// Наибольшее число рядов вкладок на экране.
pub const TAB_ROWS: usize = 3;
/// Ширина стрелки у края полосы вкладок при масштабе 1.
const TAB_ARROW: f32 = 20.0;
/// Размеры вкладки при масштабе 1: высота (вкладка стоит на нижней кромке ряда высотой
/// `size-head`), отступы слева и справа, ширина места под значок закрытия. Между значком типа,
/// именем и значком закрытия - `GAP`.
pub(crate) const TAB: f32 = 30.0;
pub(crate) const TAB_LEFT: f32 = 12.0;
pub(crate) const TAB_RIGHT: f32 = 4.0;
pub(crate) const CLOSE: f32 = 18.0;

/// Высота всех рядов вкладок: над верхним есть отступ, сами ряды стоят вплотную.
pub(in crate::draw) fn tabs_height(scale: f32, rows: usize) -> usize {
    scaled(TABS_TOP, scale) + rows * scaled(TAB, scale)
}

/// Расставляет места шириной из `widths` по рядам шириной `max_width` пикселей с промежутком `gap`.
/// Место, которое не помещается в ряд, начинает следующий. Возвращает ряд, левый и правый край
/// каждого места.
fn wrap_into_rows(widths: &[f32], max_width: f32, gap: f32) -> Vec<(usize, f32, f32)> {
    let (mut row, mut left) = (0, 0.0);

    (widths.iter())
        .map(|&place_width| {
            if left > 0.0 && left + place_width > max_width {
                (row, left) = (row + 1, 0.0);
            }
            left += place_width + gap;

            (row, left - place_width - gap, left - gap)
        })
        .collect()
}

/// Верх видимого ряда `row` от верха полосы вкладок.
pub fn tab_row_top(row: usize, scale: f32) -> usize {
    tabs_height(scale, row)
}

/// Ширина вкладки, если ширина имени файла - `name_width`: к нему добавлены отступы, значок типа и
/// место значка закрытия.
pub fn tab_width(name_width: f32, scale: f32) -> f32 {
    name_width + (TAB_LEFT + 2.0 * GAP + CLOSE + TAB_RIGHT) * scale + Size::S16.width(scale)
}

/// Места вкладок шириной `widths` (`tab_width`) в полосе `strip`: ряд, левый и правый край от края
/// полосы. Вкладки заполняют ряды по порядку, и ряды не переставляются.
pub fn tab_rects(strip: TabStrip, widths: &[f32]) -> Vec<(usize, f32, f32)> {
    let rects = tab_rects_with_gap(strip, widths, (None, None));

    rects.into_iter().flatten().collect()
}

/// Места вкладок, как у `tab_rects`, но без перетаскиваемой вкладки `dragged` (вместо её места -
/// `None`) и с пустым местом шириной `gap.1` перед вкладкой `gap.0`; если `gap.0` равно числу
/// вкладок, пустое место в конце.
fn tab_rects_with_gap(
    strip: TabStrip,
    tab_widths: &[f32],
    (dragged, gap): (Option<usize>, Option<(usize, f32)>),
) -> Vec<Option<(usize, f32, f32)>> {
    let margin = strip.margin();
    // Какая вкладка стоит на каждом месте; `None` - это пустое место.
    let mut order: Vec<_> = (0..tab_widths.len())
        .filter(|&index| Some(index) != dragged)
        .map(Some)
        .collect();
    if let Some((gap_index, _)) = gap {
        let insert_at = (order.iter())
            .position(|index| index.is_some_and(|index| index >= gap_index))
            .unwrap_or(order.len());
        order.insert(insert_at, None);
    }
    let widths: Vec<_> = (order.iter())
        .map(|index| index.map_or_else(|| gap.map_or(0.0, |gap| gap.1), |index| tab_widths[index]))
        .collect();
    let places = wrap_into_rows(&widths, strip.row_width(), strip.scale);
    let mut rects = vec![None; tab_widths.len()];
    for (index, (row, left, right)) in order.into_iter().zip(places) {
        if let Some(index) = index {
            rects[index] = Some((row, left + margin, right + margin));
        }
    }

    rects
}

/// На сколько каждая вкладка сдвинута по горизонтали и вертикали во время перетаскивания: от места
/// из `tab_rects` к месту в рядах, из которых вынута вкладка `dragged` этой полосы, а перед
/// вкладкой `gap.0` (в конце, если это число вкладок) оставлено пустое место шириной `gap.1`.
/// Вкладка, которая не помещается в ряд, переходит в следующий.
pub fn tab_spread(
    strip: TabStrip,
    widths: &[f32],
    dragged: Option<usize>,
    gap: Option<(usize, f32)>,
) -> Vec<(f32, f32)> {
    let old_rects = tab_rects(strip, widths);
    let new_rects = tab_rects_with_gap(strip, widths, (dragged, gap));
    let tab_height = scaled(TAB, strip.scale) as f32;

    (old_rects.iter().zip(new_rects))
        .map(|(&(row, left, _), new_rect)| {
            new_rect.map_or((0.0, 0.0), |(new_row, new_left, _)| {
                (new_left - left, (new_row as f32 - row as f32) * tab_height)
            })
        })
        .collect()
}

/// Перед какой вкладкой встанет брошенная в точке (`x`, `y`) полосы `strip`; число вкладок
/// означает конец. `top_row` - верхний видимый ряд полосы. Места считаются без перетаскиваемой
/// вкладки этой полосы `dragged`, как в `tab_spread`.
pub fn tab_slot(
    (x, y): (f64, f64),
    strip: TabStrip,
    widths: &[f32],
    top_row: usize,
    dragged: Option<usize>,
) -> usize {
    let y_in_rows = (y - f64::from(TABS_TOP * strip.scale)).max(0.0);
    let (x, row) = (
        x as f32,
        top_row + y_in_rows as usize / scaled(TAB, strip.scale),
    );
    let rects = tab_rects_with_gap(strip, widths, (dragged, None));
    let row_rects: Vec<_> = (rects.iter().enumerate())
        .filter_map(|(index, rect)| Some((index, rect.filter(|rect| rect.0 == row)?)))
        .collect();
    let next_tab = (row_rects.iter()).find(|(_, (_, left, right))| x < (left + right) / 2.0);
    match (next_tab, row_rects.last()) {
        (Some(&(index, _)), _) => index,
        (None, Some(&(index, _))) => index + 1,
        (None, None) => widths.len(),
    }
}
