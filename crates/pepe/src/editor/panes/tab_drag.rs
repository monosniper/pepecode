//! Протяжка вкладки: место броска в ряду или в новой панели, призрак и доезд соседей.

use std::{ops::Range, time::Instant};

use crate::paint;

/// Куда бросят вкладку, которую тянут мышью.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TabDrop {
    /// В ряд правой (`right`) или левой панели перед вкладкой `slot` общего ряда.
    Row { right: bool, slot: usize },
    /// На правую часть редактора при одной панели: вкладка встанет в новую правую.
    Split,
}

/// Вкладка, нажатая мышью: её можно протянуть в другое место.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TabDrag {
    /// Номер вкладки в общем ряду и точка окна, где её нажали.
    pub(crate) index: usize,
    pub(crate) from: (f64, f64),
    /// Левый верх вкладки в окне при нажатии: призрак идёт от него за указателем.
    pub(crate) spot: (f32, f32),
    /// Последнее место указателя.
    pub(crate) at: (f64, f64),
    /// Указатель ушёл от точки нажатия дальше порога: идёт протяжка.
    pub(crate) moving: bool,
    pub(crate) target: Option<TabDrop>,
}

/// Полоса вкладок панели: место в окне, правая ли, вкладки панели в общем ряду, верхний
/// видимый ряд.
pub(crate) type Strip = (paint::Area, bool, Range<usize>, usize);

/// Вкладки во время протяжки и после неё.
#[derive(Debug, Default)]
pub(crate) struct TabDragAnimation {
    /// Сдвиг каждой вкладки общего ряда по горизонтали и вертикали, в пикселях.
    pub(crate) shifts: Vec<(f32, f32)>,
    /// Призрак протягиваемой вкладки: её номер и левый верх в окне. После броска или отмены
    /// он доезжает до места вкладки, вкладка до того не рисуется.
    pub(crate) ghost: Option<(usize, (f32, f32))>,
    /// Время прошлого шага.
    pub(crate) at: Option<Instant>,
}

/// Путь указателя при масштабе 1, после которого нажатая вкладка начинает тянуться.
pub(crate) const TAB_DRAG_START: f64 = 5.0;
