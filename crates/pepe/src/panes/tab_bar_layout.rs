//! Раскладка полосы вкладок: ряды, вкладка под точкой и место для перетаскиваемой.

use std::path::PathBuf;

use pepe_lib::{
    editor::tabs::{tab_row, tab_top},
    infra::util::name,
};
use pepe_ui::draw::{
    Face, Fonts, PixelRect, Rect, UiStyle,
    parts::{TAB_ROWS, tab_rects, tab_row_top, tab_slot, tab_spread, tab_width},
    work_counts::{CountedLayout, count_layout},
};

use crate::exec::view::Point;

/// Ширины вкладок файлов `paths`.
fn tab_widths(paths: &[PathBuf], style: &UiStyle, fonts: &Fonts) -> Vec<f32> {
    let width = |path| {
        tab_width(
            fonts.width(Face::Body, &name(path), style.scale),
            style.scale.ui,
        )
    };

    paths.iter().map(|path| width(path)).collect()
}

/// Сколько рядов полосы шириной `width` видно, если в ней вкладки `paths`.
pub(super) fn row_count(paths: &[PathBuf], width: usize, style: &UiStyle, fonts: &Fonts) -> usize {
    let (rows, _) = tab_row(style.scale.ui, &tab_widths(paths, style, fonts), width, 0);

    rows.min(TAB_ROWS)
}

pub(super) struct TabBarLayout {
    pub(super) area: PixelRect,
    ui_scale: f32,
    widths: Vec<f32>,
    /// Ряд, левый и правый край каждой вкладки.
    tab_edges: Vec<(usize, f32, f32)>,
    /// Верхний видимый ряд.
    first_visible_row: usize,
}

impl TabBarLayout {
    pub(super) fn new(
        paths: &[PathBuf],
        rect: PixelRect,
        first_visible_row: usize,
        style: &UiStyle,
        fonts: &Fonts,
    ) -> Self {
        count_layout(CountedLayout::TabBar);
        let ui_scale = style.scale.ui;
        let widths = tab_widths(paths, style, fonts);

        TabBarLayout {
            area: rect,
            ui_scale,
            tab_edges: tab_rects(ui_scale, &widths, rect.width),
            widths,
            first_visible_row,
        }
    }

    /// Верхний ряд после прокрутки на `shift` рядов. Если есть `visible_tab`, ряд этой вкладки
    /// остаётся виден.
    pub(super) fn scrolled_top(&self, shift: isize, visible_tab: Option<usize>) -> usize {
        let index = visible_tab.unwrap_or(usize::MAX);
        let (rows, row) = tab_row(self.ui_scale, &self.widths, self.area.width, index);

        tab_top(self.first_visible_row, shift, rows, rows.min(TAB_ROWS), row)
    }

    /// Левый верхний угол вкладки в окне.
    pub(super) fn corner(&self, index: usize) -> Option<(f32, f32)> {
        let &(row, left, _) = self.tab_edges.get(index)?;
        let row_top = tab_row_top(row.saturating_sub(self.first_visible_row), self.ui_scale);

        Some((
            self.area.left as f32 + left,
            (self.area.top + row_top) as f32,
        ))
    }

    pub(super) fn width(&self, index: usize) -> Option<f32> {
        let &(_, left, right) = self.tab_edges.get(index)?;

        Some(right - left)
    }

    /// Высота одной вкладки.
    pub(super) fn height(&self) -> usize {
        tab_row_top(1, self.ui_scale) - tab_row_top(0, self.ui_scale)
    }

    /// Место вкладки, сдвинутой на `shift`, от угла полосы; `None` - её ряда не видно.
    pub(super) fn rect(&self, index: usize, shift: (f32, f32)) -> Option<Rect> {
        let &(row, left, right) = self.tab_edges.get(index)?;
        let (first_row_top, height) = (tab_row_top(0, self.ui_scale) as i32, self.height());
        let row = row as i32 - self.first_visible_row as i32;
        let top = first_row_top + row * height as i32 + shift.1.round() as i32;
        let is_visible = top + height as i32 > first_row_top && top < self.area.height as i32;

        is_visible.then_some(Rect {
            left: left + shift.0,
            top,
            width: (right + shift.0) - (left + shift.0),
            height,
        })
    }

    /// Точка окна относительно угла полосы; `None` - точка не в полосе.
    pub(super) fn local_point(&self, at: Point) -> Option<(f64, f64)> {
        let rect = crate::exec::view::Rect::from(self.area);

        rect.contains(at).then_some((at.x - rect.x, at.y - rect.y))
    }

    /// Перед какой вкладкой встанет вкладка, отпущенная в точке полосы. `dragged` - её номер, если
    /// она из этой же полосы.
    pub(super) fn drop_index(&self, point: (f64, f64), dragged: Option<usize>) -> usize {
        tab_slot(
            point,
            self.ui_scale,
            &self.widths,
            (self.area.width, self.first_visible_row),
            dragged,
        )
    }

    /// Насколько сдвинуть вкладки, если `dragged` вынута, а перед вкладкой `gap.0` нужно место
    /// шириной `gap.1`.
    pub(super) fn drag_shifts(
        &self,
        dragged: Option<usize>,
        gap: Option<(usize, f32)>,
    ) -> Vec<(f32, f32)> {
        tab_spread(self.ui_scale, &self.widths, self.area.width, dragged, gap)
    }
}
