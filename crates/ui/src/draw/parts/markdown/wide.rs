//! Блок кода или таблица шире колонки: на сколько их содержимое сдвинуто вбок, где оно обрезано и
//! где лежит полоса прокрутки.

use std::ops::Range;

use super::Document;
use crate::draw::{PixelRect, scrollbar::bar_width};

/// Блок документа, который прокручивается вбок. Таблица - один такой блок из всех своих строк.
#[derive(Clone, Debug)]
pub struct WideBlock {
    /// Номера блоков документа.
    blocks: Range<usize>,
    /// Левый и правый край видимой части.
    edges: (f32, f32),
    /// Верх от начала документа и высота.
    rows: (f32, f32),
    /// Края полосы прокрутки, её верх от начала документа и высота.
    bar_edges: (f32, f32),
    bar_top: f32,
    bar_height: usize,
    max_shift: usize,
    /// На сколько пикселей содержимое сдвинуто влево.
    pub(super) shift: f32,
}

impl WideBlock {
    /// Блок, содержимое которого шире видимой части на `overflow` пикселей; `None`, если оно
    /// помещается.
    pub(super) fn new(
        blocks: Range<usize>,
        edges: (f32, f32),
        rows: (f32, f32),
        overflow: f32,
        (bar_edges, bar_top): ((f32, f32), f32),
        scale: f32,
    ) -> Option<WideBlock> {
        let max_shift = overflow as usize;

        (max_shift > 0).then_some(WideBlock {
            blocks,
            edges,
            rows,
            bar_edges,
            bar_top,
            bar_height: bar_width(scale),
            max_shift,
            shift: 0.0,
        })
    }

    /// Номер блока документа, с которого он начинается.
    pub fn first_block(&self) -> usize {
        self.blocks.start
    }

    /// Наибольший сдвиг в пикселях.
    pub fn max_shift(&self) -> usize {
        self.max_shift
    }

    /// Видимая часть в области высотой `height`: по высоте не обрезана.
    pub(super) fn clip(&self, height: usize) -> PixelRect {
        let left = self.edges.0.ceil().max(0.0) as usize;

        PixelRect {
            left,
            top: 0,
            width: (self.edges.1.floor().max(0.0) as usize).saturating_sub(left),
            height,
        }
    }

    pub(super) fn shows_x(&self, x: f32) -> bool {
        self.edges.0 <= x && x < self.edges.1
    }

    /// Какая точка несдвинутого содержимого видна в `x`. Точка за краем встаёт на ближний край.
    pub(super) fn content_x(&self, x: f32) -> f32 {
        x.min(self.edges.1).max(self.edges.0) + self.shift
    }

    /// Полоса прокрутки в области, документ которой прокручен на `scroll_top`: левый край, верх,
    /// ширина и высота.
    pub fn bar_rect(&self, scroll_top: f32) -> (usize, i32, usize, usize) {
        let (left, right) = (
            self.bar_edges.0.max(0.0) as usize,
            self.bar_edges.1.max(0.0) as usize,
        );
        let top = (self.bar_top - scroll_top).round() as i32;

        (left, top, right.saturating_sub(left), self.bar_height)
    }

    /// Лежит ли точка `(x, y)` области в блоке или на его полосе прокрутки.
    fn contains(&self, (x, y): (f32, f32), scroll_top: f32) -> bool {
        let (top, height) = self.rows;
        let bottom = (top + height).max(self.bar_top + self.bar_height as f32);

        self.shows_x(x) && (top..bottom).contains(&(y + scroll_top))
    }
}

impl Document {
    /// Блоки шире колонки сверху вниз.
    pub fn wide_blocks(&self) -> &[WideBlock] {
        &self.wide_blocks
    }

    /// Сдвигает вбок содержимое широких блоков: `shift_of` по номеру первого блока даёт сдвиг в
    /// пикселях.
    pub fn shift_wide_blocks(&mut self, shift_of: impl Fn(usize) -> f32) {
        for wide_block in &mut self.wide_blocks {
            wide_block.shift = shift_of(wide_block.first_block());
        }
    }

    /// Широкий блок под точкой `at` от угла области при прокрутке `scroll_top`.
    pub fn wide_block_at(&self, at: (f32, f32), scroll_top: f32) -> Option<&WideBlock> {
        self.wide_blocks
            .iter()
            .find(|wide_block| wide_block.contains(at, scroll_top))
    }

    /// Широкий блок, в который входит блок документа номер `block`.
    pub(super) fn wide_block_of(&self, block: usize) -> Option<&WideBlock> {
        let index = self
            .wide_blocks
            .partition_point(|wide_block| wide_block.blocks.end <= block);

        self.wide_blocks
            .get(index)
            .filter(|wide_block| wide_block.blocks.contains(&block))
    }
}
