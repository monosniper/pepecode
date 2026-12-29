//! Записи отладки о показываемой работе: когда она началась, сменилась и кончилась и чья она.

use std::{sync::Arc, time::Instant};

use pepe_lib::lsp::server_name;

use super::{Status, view::shown_work};
use crate::{
    exec::{ComponentId, ViewReader, view::WorkView},
    servers::view::ServerActivity,
};

/// Работа, о которой сказано в журнале.
pub(super) struct LoggedWork {
    work: WorkView,
    owner: WorkOwner,
    shown_at: Instant,
}

/// Чья работа показана.
#[derive(PartialEq)]
struct WorkOwner {
    component: ComponentId,
    /// Имена занятых ею серверов и их работы.
    servers: Vec<(String, Option<Arc<str>>)>,
}

impl WorkOwner {
    fn of(work: WorkView, views: &ViewReader) -> Self {
        let component = work.id.component;
        let is_of_servers = component == ComponentId::Servers;
        let servers = views.ids::<ServerActivity>().filter(|_| is_of_servers);
        let servers = servers.filter_map(|command| {
            let server = views.read::<ServerActivity>(command)?;
            let is_shown = u64::from(server.process) == work.id.number;

            is_shown.then(|| {
                (
                    server_name(command).unwrap_or_default(),
                    server.works.clone(),
                )
            })
        });

        WorkOwner {
            component,
            servers: servers.collect(),
        }
    }

    fn text(&self) -> String {
        let servers = self.servers.iter().map(|(server, works)| {
            let works = works.as_deref().unwrap_or_default();

            format!(", {server} {works}")
        });
        let servers: String = servers.collect();

        format!("{:?}{servers}", self.component)
    }
}

impl Status {
    /// Пишет в журнал, чем показываемая работа отличается от записанной.
    pub(super) fn log_work(&mut self, now: Instant, views: &ViewReader) {
        let shown = shown_work(views).map(|work| (work, WorkOwner::of(work, views)));
        let percent = |work: WorkView| {
            (work.percent).map_or_else(String::new, |percent| format!(" {percent}%"))
        };
        let logged = self.logged_work.take();
        let is_same_work = |logged: &LoggedWork| {
            shown.as_ref().is_some_and(|(work, _)| {
                (work.id, work.label) == (logged.work.id, logged.work.label)
            })
        };
        let continued = match logged {
            Some(logged) if !is_same_work(&logged) => {
                debug_log!(
                    "work",
                    "конец {:?}{}, {} мс: {}",
                    logged.work.label,
                    percent(logged.work),
                    now.saturating_duration_since(logged.shown_at).as_millis(),
                    logged.owner.text()
                );

                None
            }
            logged => logged,
        };
        let Some((work, owner)) = shown else {
            return;
        };
        let shown_at = continued.as_ref().map_or(now, |logged| logged.shown_at);
        let is_known = (continued.as_ref())
            .is_some_and(|logged| (logged.work, &logged.owner) == (work, &owner));
        if !is_known {
            debug_log!(
                "work",
                "{} {:?}{}: {}",
                if continued.is_some() {
                    "смена"
                } else {
                    "начало"
                },
                work.label,
                percent(work),
                owner.text()
            );
        }
        self.logged_work = Some(LoggedWork {
            work,
            owner,
            shown_at,
        });
    }
}
