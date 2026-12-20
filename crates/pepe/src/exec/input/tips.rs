//! Когда показать подсказку места под указателем.

use std::time::{Duration, Instant};

use super::{Source, TipText};
use crate::exec::view::AreaRef;

/// Сколько указатель стоит на месте до подсказки-строки.
const DELAY: Duration = Duration::from_millis(500);

type Place = (AreaRef, Source);

#[derive(Default)]
pub(super) struct TipWait {
    /// Место под указателем и срок его подсказки.
    over: Option<(Place, Instant)>,
    /// Когда подсказку показывали последний раз.
    shown: Option<Instant>,
}

impl TipWait {
    /// Когда показать подсказку `text` места `place`: не позже `now` - уже показывать. Сразу
    /// после соседней пауза не выдерживается.
    pub(super) fn due(
        &mut self,
        under: Option<(Place, &TipText)>,
        now: Instant,
    ) -> Option<Instant> {
        let Some((place, text)) = under else {
            self.over = None;
            return None;
        };
        let delay = match text {
            TipText::Button { .. } => Duration::ZERO,
            TipText::Text(_) => DELAY,
        };
        let warm = self.shown.is_some_and(|at| now - at < delay);
        let at = match self.over.take() {
            Some((over, at)) if over == place => at,
            _ if warm => now,
            _ => now + delay,
        };
        self.over = Some((place, at));
        if at <= now {
            self.shown = Some(now);
        }

        Some(at)
    }
}
