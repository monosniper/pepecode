//! Когда показать подсказку места, над которым стоит указатель.

use std::time::{Duration, Instant};

use super::{HitSpot, TooltipText};
use crate::exec::view::AreaKey;

/// Сколько указатель должен простоять до появления подсказки-строки.
pub(crate) const TOOLTIP_DELAY: Duration = Duration::from_millis(500);

type AreaSpot = (AreaKey, HitSpot);

#[derive(Default)]
pub(super) struct TooltipTimer {
    /// Место под указателем и когда показать его подсказку.
    hovered: Option<(AreaSpot, Instant)>,
    last_shown: Option<Instant>,
}

impl TooltipTimer {
    /// Когда показать подсказку места `hovered` под указателем; если не позже `now` - показывать уже.
    /// Если только что была видна подсказка соседнего места, новая появляется без задержки.
    pub(super) fn show_at(
        &mut self,
        hovered: Option<(AreaSpot, &TooltipText)>,
        now: Instant,
    ) -> Option<Instant> {
        let Some((area_spot, text)) = hovered else {
            self.hovered = None;
            return None;
        };
        let delay = match text {
            TooltipText::Button { .. } => Duration::ZERO,
            TooltipText::Text(_) | TooltipText::Card(_) => TOOLTIP_DELAY,
        };
        let is_recently_shown = self
            .last_shown
            .is_some_and(|shown_at| now - shown_at < delay);
        let show_at = match self.hovered.take() {
            Some((last_spot, show_at)) if last_spot == area_spot => show_at,
            _ if is_recently_shown => now,
            _ => now + delay,
        };
        self.hovered = Some((area_spot, show_at));
        if show_at <= now {
            self.last_shown = Some(now);
        }

        Some(show_at)
    }
}
