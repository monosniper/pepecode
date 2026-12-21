//! Полоса вкладок: вкладки рядами, место под точкой и бросок.

use std::path::PathBuf;

use pepe_lib::{
    editor::tabs::{tab_row, tab_top},
    infra::util::name,
};
use pepe_ui::draw::{
    Area, Face, Fonts, Look, Rect,
    pen::{TAB_ROWS, tab_places, tab_row_top, tab_slot, tab_spread, tab_width},
};

use crate::exec::view::Point;

/// Ширины вкладок файлов `row`.
fn sizes(row: &[PathBuf], look: &Look, fonts: &Fonts) -> Vec<f32> {
    let width = |path| {
        tab_width(
            fonts.width(Face::Body, &name(path), look.scale),
            look.scale.ui,
        )
    };

    row.iter().map(|path| width(path)).collect()
}

/// Сколько рядов занимают на экране вкладки `row` в полосе шириной `width`.
pub(super) fn page(row: &[PathBuf], width: usize, look: &Look, fonts: &Fonts) -> usize {
    let (rows, _) = tab_row(look.scale.ui, &sizes(row, look, fonts), width, 0);

    rows.min(TAB_ROWS)
}

pub(super) struct Strip {
    pub(super) area: Area,
    ui: f32,
    sizes: Vec<f32>,
    /// Ряд, левый и правый край каждой вкладки.
    places: Vec<(usize, f32, f32)>,
    /// Верхний видимый ряд.
    top: usize,
}

impl Strip {
    pub(super) fn new(row: &[PathBuf], area: Area, top: usize, look: &Look, fonts: &Fonts) -> Self {
        let ui = look.scale.ui;
        let sizes = sizes(row, look, fonts);

        Strip {
            area,
            ui,
            places: tab_places(ui, &sizes, area.width),
            sizes,
            top,
        }
    }

    /// Верхний ряд после прокрутки на `shift` рядов; виден и ряд вкладки `show`.
    pub(super) fn rolled(&self, shift: isize, show: Option<usize>) -> usize {
        let shown = show.unwrap_or(usize::MAX);
        let (rows, row) = tab_row(self.ui, &self.sizes, self.area.width, shown);

        tab_top(self.top, shift, rows, rows.min(TAB_ROWS), row)
    }

    /// Левый верх вкладки в окне.
    pub(super) fn spot(&self, at: usize) -> Option<(f32, f32)> {
        let &(row, left, _) = self.places.get(at)?;
        let above = tab_row_top(row.saturating_sub(self.top), self.ui);

        Some((self.area.left as f32 + left, (self.area.top + above) as f32))
    }

    pub(super) fn width(&self, at: usize) -> Option<f32> {
        let &(_, left, right) = self.places.get(at)?;

        Some(right - left)
    }

    /// Высота вкладки.
    pub(super) fn height(&self) -> usize {
        tab_row_top(1, self.ui) - tab_row_top(0, self.ui)
    }

    /// Вкладка, сдвинутая на `shift`, от угла полосы; `None` - её ряда не видно.
    pub(super) fn rect(&self, at: usize, shift: (f32, f32)) -> Option<Rect> {
        let &(row, left, right) = self.places.get(at)?;
        let (above, height) = (tab_row_top(0, self.ui) as i32, self.height());
        let row = row as i32 - self.top as i32;
        let top = above + row * height as i32 + shift.1.round() as i32;
        let seen = top + height as i32 > above && top < self.area.height as i32;

        seen.then_some(Rect {
            left: left + shift.0,
            top,
            width: (right + shift.0) - (left + shift.0),
            height,
        })
    }

    /// Точка окна от угла полосы; мимо полосы - `None`.
    pub(super) fn inside(&self, at: Point) -> Option<(f64, f64)> {
        let place = crate::exec::view::Rect::from(self.area);

        place
            .contains(at)
            .then_some((at.x - place.x, at.y - place.y))
    }

    /// Перед какой вкладкой встанет брошенная в точке полосы; `dragged` - она сама, если отсюда.
    pub(super) fn slot(&self, at: (f64, f64), dragged: Option<usize>) -> usize {
        tab_slot(
            at,
            self.ui,
            &self.sizes,
            (self.area.width, self.top),
            dragged,
        )
    }

    /// Сдвиги вкладок, когда `dragged` вынута, а перед `gap.0` открыто место шириной `gap.1`.
    pub(super) fn spread(
        &self,
        dragged: Option<usize>,
        gap: Option<(usize, f32)>,
    ) -> Vec<(f32, f32)> {
        tab_spread(self.ui, &self.sizes, self.area.width, dragged, gap)
    }
}
