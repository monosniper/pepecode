//! Полоса вкладок: вкладки рядами, место под точкой и бросок.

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

/// Ширины вкладок файлов `row`.
fn tab_widths(row: &[PathBuf], style: &UiStyle, fonts: &Fonts) -> Vec<f32> {
    let width = |path| {
        tab_width(
            fonts.width(Face::Body, &name(path), style.scale),
            style.scale.ui,
        )
    };

    row.iter().map(|path| width(path)).collect()
}

/// Сколько рядов занимают на экране вкладки `row` в полосе шириной `width`.
pub(super) fn row_count(row: &[PathBuf], width: usize, style: &UiStyle, fonts: &Fonts) -> usize {
    let (rows, _) = tab_row(style.scale.ui, &tab_widths(row, style, fonts), width, 0);

    rows.min(TAB_ROWS)
}

pub(super) struct TabBarLayout {
    pub(super) area: PixelRect,
    ui_scale: f32,
    widths: Vec<f32>,
    /// Ряд, левый и правый край каждой вкладки.
    places: Vec<(usize, f32, f32)>,
    /// Верхний видимый ряд.
    first_visible_row: usize,
}

impl TabBarLayout {
    pub(super) fn new(
        row: &[PathBuf],
        rect: PixelRect,
        first_visible_row: usize,
        style: &UiStyle,
        fonts: &Fonts,
    ) -> Self {
        count_layout(CountedLayout::TabBar);
        let ui_scale = style.scale.ui;
        let widths = tab_widths(row, style, fonts);

        TabBarLayout {
            area: rect,
            ui_scale,
            places: tab_rects(ui_scale, &widths, rect.width),
            widths,
            first_visible_row,
        }
    }

    /// Верхний ряд после прокрутки на `shift` рядов; виден и ряд вкладки `show`.
    pub(super) fn scrolled_top(&self, shift: isize, show: Option<usize>) -> usize {
        let shown = show.unwrap_or(usize::MAX);
        let (rows, row) = tab_row(self.ui_scale, &self.widths, self.area.width, shown);

        tab_top(self.first_visible_row, shift, rows, rows.min(TAB_ROWS), row)
    }

    /// Левый верх вкладки в окне.
    pub(super) fn corner(&self, at: usize) -> Option<(f32, f32)> {
        let &(row, left, _) = self.places.get(at)?;
        let above = tab_row_top(row.saturating_sub(self.first_visible_row), self.ui_scale);

        Some((self.area.left as f32 + left, (self.area.top + above) as f32))
    }

    pub(super) fn width(&self, at: usize) -> Option<f32> {
        let &(_, left, right) = self.places.get(at)?;

        Some(right - left)
    }

    /// Высота вкладки.
    pub(super) fn height(&self) -> usize {
        tab_row_top(1, self.ui_scale) - tab_row_top(0, self.ui_scale)
    }

    /// Вкладка, сдвинутая на `shift`, от угла полосы; `None` - её ряда не видно.
    pub(super) fn rect(&self, at: usize, shift: (f32, f32)) -> Option<Rect> {
        let &(row, left, right) = self.places.get(at)?;
        let (above, height) = (tab_row_top(0, self.ui_scale) as i32, self.height());
        let row = row as i32 - self.first_visible_row as i32;
        let top = above + row * height as i32 + shift.1.round() as i32;
        let is_visible = top + height as i32 > above && top < self.area.height as i32;

        is_visible.then_some(Rect {
            left: left + shift.0,
            top,
            width: (right + shift.0) - (left + shift.0),
            height,
        })
    }

    /// Точка окна от угла полосы; мимо полосы - `None`.
    pub(super) fn local_point(&self, at: Point) -> Option<(f64, f64)> {
        let place = crate::exec::view::Rect::from(self.area);

        place
            .contains(at)
            .then_some((at.x - place.x, at.y - place.y))
    }

    /// Перед какой вкладкой встанет брошенная в точке полосы; `dragged` - она сама, если отсюда.
    pub(super) fn drop_index(&self, at: (f64, f64), dragged: Option<usize>) -> usize {
        tab_slot(
            at,
            self.ui_scale,
            &self.widths,
            (self.area.width, self.first_visible_row),
            dragged,
        )
    }

    /// Сдвиги вкладок, когда `dragged` вынута, а перед `gap.0` открыто место шириной `gap.1`.
    pub(super) fn drag_shifts(
        &self,
        dragged: Option<usize>,
        gap: Option<(usize, f32)>,
    ) -> Vec<(f32, f32)> {
        tab_spread(self.ui_scale, &self.widths, self.area.width, dragged, gap)
    }
}
