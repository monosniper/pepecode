//! Полоса прокрутки: место и рисование.

use pepe_ui::{draw::Scale, paint};

/// Левый край полосы в области шириной `width`.
pub fn left(width: usize, scale: Scale) -> usize {
    paint::bar_left(width, scale.ui)
}
