//! Раскладка полосы вкладок: ряды, вкладка под точкой и место для перетаскиваемой.

use std::path::{Path, PathBuf};

use pepe_lib::infra::util::shown_file_name;

use pepe_core::ShownName;

use pepe_lib::{
    editor::tabs::{tab_row_count, tab_top},
    viewers::markdown_page::GitPage,
};
use pepe_ui::draw::{
    Face, Fonts, PixelRect, Rect, UiStyle,
    parts::{
        TAB_ROWS, TabArrow, TabStrip, tab_rects, tab_row_top, tab_slot, tab_spread, tab_width,
    },
    work_counts::{CountedLayout, count_layout},
};

use crate::exec::view::Point;
use pepe_ui::text::t;

/// Надпись вкладки: имя файла, а у вкладки git - её название.
pub(super) fn tab_name(path: &Path) -> ShownName<'_> {
    GitPage::of(path).map_or_else(
        || shown_file_name(path),
        |page| ShownName::plain(t(page.title())),
    )
}

/// Ширины вкладок файлов `paths`.
fn tab_widths(paths: &[PathBuf], style: &UiStyle, fonts: &Fonts) -> Vec<f32> {
    let width = |path| {
        tab_width(
            fonts.width(Face::Body, &tab_name(path).text, style.scale),
            style.scale.ui,
        )
    };

    paths.iter().map(|path| width(path)).collect()
}

/// Сколько рядов в полосе шириной `width`, если в ней вкладки `paths`.
pub(super) fn row_count(paths: &[PathBuf], width: usize, style: &UiStyle, fonts: &Fonts) -> usize {
    let strip = TabStrip {
        scale: style.scale.ui,
        width,
        has_arrows: false,
    };
    tab_row_count(strip, &tab_widths(paths, style, fonts))
}

/// Как стоит показанная вкладка: её ряд, сколько рядов всего и сколько видно.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct ShownTabRow {
    row: Option<usize>,
    rows: usize,
    visible_rows: usize,
}

pub(super) struct TabBarLayout {
    pub(super) area: PixelRect,
    strip: TabStrip,
    widths: Vec<f32>,
    /// Ряд, левый и правый край каждой вкладки.
    tab_edges: Vec<(usize, f32, f32)>,
    rows: usize,
    visible_rows: usize,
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
        let scale = style.scale.ui;
        let mut strip = TabStrip {
            scale,
            width: rect.width,
            has_arrows: false,
        };
        let mut widths = tab_widths(paths, style, fonts);
        let row_height = tab_row_top(1, scale) - tab_row_top(0, scale);
        let visible_rows = rect.height.saturating_sub(tab_row_top(0, scale)) / row_height;
        let visible_rows = visible_rows.clamp(1, TAB_ROWS);
        let all_rows = tab_row_count(strip, &widths);
        strip.has_arrows = visible_rows < TAB_ROWS && all_rows > visible_rows;
        for width in &mut widths {
            *width = width.min(strip.row_width());
        }
        let rows = tab_row_count(strip, &widths);

        TabBarLayout {
            area: rect,
            strip,
            tab_edges: tab_rects(strip, &widths),
            widths,
            rows,
            visible_rows: visible_rows.min(rows),
            first_visible_row,
        }
    }

    /// Как стоит вкладка с номером `index`.
    pub(super) fn shown_tab_row(&self, index: Option<usize>) -> ShownTabRow {
        let tab_edges = index.and_then(|index| self.tab_edges.get(index));

        ShownTabRow {
            row: tab_edges.map(|&(row, ..)| row),
            rows: self.rows,
            visible_rows: self.visible_rows,
        }
    }

    /// Верхний ряд после прокрутки на `shift` рядов. Если есть `visible_tab`, её ряд остаётся виден.
    pub(super) fn scrolled_top(&self, shift: isize, visible_tab: Option<ShownTabRow>) -> usize {
        let row = visible_tab.and_then(|tab| tab.row);

        tab_top(
            self.first_visible_row,
            shift,
            self.rows,
            self.visible_rows,
            row,
        )
    }

    /// Стоят ли по краям стрелки: полоса узкая, и видны не все ряды.
    pub(super) fn has_arrows(&self) -> bool {
        self.strip.has_arrows
    }

    /// Стрелки по краям полосы. Под указателем - `hovered`: та, что листает вперёд, или назад.
    pub(super) fn arrows(&self, hovered: Option<bool>) -> Vec<TabArrow> {
        if !self.has_arrows() {
            return Vec::new();
        }
        let arrows = self.strip.arrows(self.area.height).into_iter();

        arrows
            .zip([false, true])
            .map(|(rect, is_forward)| TabArrow {
                rect,
                is_forward,
                is_enabled: match is_forward {
                    true => self.first_visible_row + self.visible_rows < self.rows,
                    false => self.first_visible_row > 0,
                },
                hovered: hovered == Some(is_forward),
            })
            .collect()
    }

    /// Левый верхний угол вкладки в окне.
    pub(super) fn corner(&self, index: usize) -> Option<(f32, f32)> {
        let &(row, left, _) = self.tab_edges.get(index)?;
        let row_top = tab_row_top(row.saturating_sub(self.first_visible_row), self.strip.scale);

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
        tab_row_top(1, self.strip.scale) - tab_row_top(0, self.strip.scale)
    }

    /// Место вкладки, сдвинутой на `shift`, от угла полосы; `None` - её ряда не видно.
    pub(super) fn rect(&self, index: usize, shift: (f32, f32)) -> Option<Rect> {
        let &(row, left, right) = self.tab_edges.get(index)?;
        let (first_row_top, height) = (tab_row_top(0, self.strip.scale) as i32, self.height());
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
            self.strip,
            &self.widths,
            self.first_visible_row,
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
        tab_spread(self.strip, &self.widths, dragged, gap)
    }
}
