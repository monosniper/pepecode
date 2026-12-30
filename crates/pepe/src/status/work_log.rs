//! Записи отладки о показываемой работе: когда она началась, сменилась и кончилась и чья она.

use std::time::Instant;

use super::{Status, view::shown_work};
use crate::exec::{ViewReader, view::WorkView};

/// Работа, о которой сказано в журнале.
pub(super) struct LoggedWork {
    work: WorkView,
    shown_at: Instant,
}

/// Чья работа и чем занята.
fn owner(work: &WorkView) -> String {
    let steps = work.steps.as_ref();
    let steps = steps.map_or_else(String::new, |steps| format!(", {steps}"));

    format!("{:?}{steps}", work.id.component)
}

impl Status {
    /// Пишет в журнал, чем показываемая работа отличается от записанной.
    pub(super) fn log_work(&mut self, now: Instant, views: &ViewReader) {
        let shown = shown_work(views);
        let percent = |work: &WorkView| {
            (work.percent).map_or_else(String::new, |percent| format!(" {percent}%"))
        };
        let logged = self.logged_work.take();
        let is_same_work = |logged: &LoggedWork| {
            (shown.as_ref())
                .is_some_and(|work| (work.id, work.label) == (logged.work.id, logged.work.label))
        };
        let continued = match logged {
            Some(logged) if !is_same_work(&logged) => {
                debug_log!(
                    "work",
                    "конец {:?}{}, {} мс: {}",
                    logged.work.label,
                    percent(&logged.work),
                    now.saturating_duration_since(logged.shown_at).as_millis(),
                    owner(&logged.work)
                );

                None
            }
            logged => logged,
        };
        let Some(work) = shown else {
            return;
        };
        let shown_at = continued.as_ref().map_or(now, |logged| logged.shown_at);
        if (continued.as_ref()).is_none_or(|logged| logged.work != work) {
            debug_log!(
                "work",
                "{} {:?}{}: {}",
                if continued.is_some() {
                    "смена"
                } else {
                    "начало"
                },
                work.label,
                percent(&work),
                owner(&work)
            );
        }
        self.logged_work = Some(LoggedWork { work, shown_at });
    }
}
