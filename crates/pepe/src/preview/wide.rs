//! Прокрутка вбок блоков кода и таблиц Markdown, которые шире колонки: у каждого она своя.

use std::time::Instant;

use pepe_lib::editor::scroll::WheelInput;
use pepe_ui::{
    draw::parts::{Document, WideBlock},
    markdown::{Block, moved_blocks},
};

use crate::widget::scroll::{Scroll, ScrollRange, ScrollbarGeometry};

/// Прокрутка блока, который начинается с блока документа номер `block`. `left` - левый край
/// видимого в пикселях.
#[derive(Debug, Default)]
struct WideScroll {
    block: usize,
    left: f64,
    scroll: Scroll,
}

/// Прокрутка широких блоков одного документа. Блока, который ещё не прокручивали, здесь нет.
#[derive(Debug, Default)]
pub(super) struct WideScrolls(Vec<WideScroll>);

/// Размеры полосы прокрутки блока при масштабе `scale`.
fn bar_geometry(wide_block: &WideBlock, scale: f32) -> ScrollbarGeometry {
    let (_, _, width, _) = wide_block.bar_rect(0.0);

    ScrollbarGeometry {
        height: width,
        line: 1,
        scale,
        rows: wide_block.max_shift() + 1,
    }
}

impl WideScrolls {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Левый край каждого прокрученного блока по номеру блока.
    pub(super) fn positions(&self) -> Vec<(usize, f64)> {
        self.0.iter().map(|it| (it.block, it.left)).collect()
    }

    fn get(&self, block: usize) -> Option<&WideScroll> {
        self.0.iter().find(|it| it.block == block)
    }

    fn get_or_add(&mut self, block: usize) -> &mut WideScroll {
        let index = match self.0.iter().position(|it| it.block == block) {
            Some(index) => index,
            None => {
                self.0.push(WideScroll {
                    block,
                    ..WideScroll::default()
                });

                self.0.len() - 1
            }
        };

        &mut self.0[index]
    }

    /// Левый край видимого, нарисованный в `now`.
    pub(super) fn drawn_left(&self, block: usize, now: Instant) -> f64 {
        self.get(block)
            .map_or(0.0, |it| it.scroll.drawn_position(it.left, now))
    }

    /// Начало и длина ползунка блока в `now`; `None` - полоса слишком коротка для него.
    pub(super) fn thumb(
        &self,
        wide_block: &WideBlock,
        scale: f32,
        now: Instant,
    ) -> Option<(f64, f64)> {
        bar_geometry(wide_block, scale).thumb(self.drawn_left(wide_block.first_block(), now))
    }

    /// Непрозрачность полосы прокрутки блока.
    pub(super) fn bar_alpha(&self, block: usize, now: Instant) -> u32 {
        self.get(block)
            .map_or(0, |it| it.scroll.scrollbar_alpha(now))
    }

    /// Прокручивает блок колесом или пальцами; путь `input` - в пикселях.
    pub(super) fn wheel(&mut self, wide_block: &WideBlock, input: WheelInput, now: Instant) {
        let it = self.get_or_add(wide_block.first_block());
        let range = ScrollRange {
            position: it.left,
            max: wide_block.max_shift() as f64,
        };
        it.left += it.scroll.wheel(input, range, now);
    }

    /// Ползунок блока тянут к точке `x` его полосы.
    pub(super) fn drag_bar(&mut self, wide_block: &WideBlock, x: f64, scale: f32, now: Instant) {
        let it = self.get_or_add(wide_block.first_block());
        let geometry = bar_geometry(wide_block, scale);
        it.left += it.scroll.drag_bar(x, geometry, it.left, now);
    }

    /// Блок, чей ползунок держат: пока его тянут, правка текста может сменить номер блока.
    pub(super) fn held_bar(&self) -> Option<usize> {
        self.0
            .iter()
            .find(|it| it.scroll.is_bar_held())
            .map(|it| it.block)
    }

    pub(super) fn release_bar(&mut self) {
        for it in &mut self.0 {
            it.scroll.release_bar();
        }
    }

    /// Указатель встал на полосу блока.
    pub(super) fn enter_bar(&mut self, block: usize, now: Instant) {
        self.get_or_add(block).scroll.hover_bar(true, now);
    }

    /// Указатель ушёл с полосы.
    pub(super) fn leave_bar(&mut self, now: Instant) {
        for it in self.0.iter_mut().filter(|it| it.scroll.is_bar_hovered()) {
            it.scroll.hover_bar(false, now);
        }
    }

    /// Переносит прокрутку на новые номера блоков: текст правили, и документ `old` стал `new`.
    /// Прокрутка исчезнувших блоков забывается.
    pub(super) fn follow_edit(&mut self, old: &[Block], new: &[Block]) {
        if self.is_empty() {
            return;
        }
        let moved_blocks = moved_blocks(old, new);
        self.0.retain_mut(|it| {
            let new_block = moved_blocks
                .iter()
                .find(|(old_block, _)| *old_block == it.block);
            if let Some((_, new_block)) = new_block {
                it.block = *new_block;
            }

            new_block.is_some()
        });
    }

    /// Возвращает прокрутку в пределы разложенного документа. Блок, который теперь помещается в
    /// колонку, снова начинается с левого края.
    pub(super) fn clamp_to(&mut self, document: &Document, now: Instant) {
        self.0.retain_mut(|it| {
            let mut wide_blocks = document.wide_blocks().iter();
            let Some(wide_block) = wide_blocks.find(|wide| wide.first_block() == it.block) else {
                return false;
            };
            let max = wide_block.max_shift() as f64;
            if it.left.max(it.scroll.drawn_position(it.left, now)) > max {
                it.left = (it.left + it.scroll.stop(it.left, now)).min(max);
            }

            true
        });
    }

    /// Прерывает плавную прокрутку и убирает полосы: документа больше не видно.
    pub(super) fn hide(&mut self, now: Instant) {
        for it in &mut self.0 {
            it.left += it.scroll.hide(it.left, now);
        }
    }

    /// Когда рисовать следующий кадр; `true` - до этого времени нужен каждый кадр.
    pub(super) fn next_redraw(&self, now: Instant) -> Option<(Instant, bool)> {
        (self.0.iter())
            .filter_map(|it| it.scroll.next_redraw(now))
            .min_by_key(|&(at, every_frame)| (!every_frame, at))
    }
}
