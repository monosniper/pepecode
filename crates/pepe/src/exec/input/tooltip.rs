//! Когда показать подсказку места под указателем.

use std::time::{Duration, Instant};

use super::{HitSpot, TooltipText};
use crate::exec::view::AreaKey;

/// Сколько указатель стоит на месте до подсказки-строки.
pub(crate) const TOOLTIP_DELAY: Duration = Duration::from_millis(500);

type AreaSpot = (AreaKey, HitSpot);

#[derive(Default)]
pub(super) struct TooltipTimer {
    /// Место под указателем и срок его подсказки.
    hovered: Option<(AreaSpot, Instant)>,
    /// Когда подсказку показывали последний раз.
    last_shown: Option<Instant>,
}

impl TooltipTimer {
    /// Когда показать подсказку места под указателем `under`: не позже `now` - уже показывать. Сразу
    /// после соседней пауза не выдерживается.
    pub(super) fn show_at(
        &mut self,
        under: Option<(AreaSpot, &TooltipText)>,
        now: Instant,
    ) -> Option<Instant> {
        let Some((place, text)) = under else {
            self.hovered = None;
            return None;
        };
        let delay = match text {
            TooltipText::Button { .. } => Duration::ZERO,
            TooltipText::Text(_) => TOOLTIP_DELAY,
        };
        let warm = self.last_shown.is_some_and(|at| now - at < delay);
        let at = match self.hovered.take() {
            Some((over, at)) if over == place => at,
            _ if warm => now,
            _ => now + delay,
        };
        self.hovered = Some((place, at));
        if at <= now {
            self.last_shown = Some(now);
        }

        Some(at)
    }
}
