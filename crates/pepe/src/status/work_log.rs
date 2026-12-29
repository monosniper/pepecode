//! Записи отладки о показываемой работе: когда она началась, сменилась и кончилась и чья она.

use std::{sync::Arc, time::Instant};

use pepe_lib::lsp::server_name;

use super::{Status, view::current_indicator};
use crate::{
    exec::{
        ComponentId, ViewReader,
        view::{Activity, ActivityView},
    },
    servers::view::ServerActivity,
};

/// Работа, о которой сказано в журнале.
pub(super) struct LoggedWork {
    activity: ActivityView,
    owner: WorkOwner,
    shown_at: Instant,
}

/// Чья работа показана.
#[derive(PartialEq)]
struct WorkOwner {
    /// Компонент, который следит за чужим процессом; `None` - работа самого редактора.
    component: Option<ComponentId>,
    /// Имена занятых ею серверов и их работы.
    servers: Vec<(String, Option<Arc<str>>)>,
}

impl WorkOwner {
    fn of(activity: ActivityView, views: &ViewReader) -> Self {
        let component = (views.ids::<Activity>())
            .find(|id| views.read::<Activity>(id) == Some(&Some(activity)))
            .copied();
        // Сервер узнаётся по времени, с которого он занят: оно же стоит у показанной работы.
        let is_of_servers = component == Some(ComponentId::Servers);
        let servers = views.ids::<ServerActivity>().filter(|_| is_of_servers);
        let servers = servers.filter_map(|command| {
            let server = views.read::<ServerActivity>(command)?;
            let is_shown = server
                .busy
                .is_some_and(|(since, _)| since == activity.since);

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
        let component = (self.component).map_or_else(|| "Exec".into(), |it| format!("{it:?}"));
        let servers = self.servers.iter().map(|(server, works)| {
            let works = works.as_deref().unwrap_or_default();

            format!(", {server} {works}")
        });

        [component].into_iter().chain(servers).collect()
    }
}

impl Status {
    /// Пишет в журнал, чем показываемая работа отличается от записанной.
    pub(super) fn log_work(&mut self, now: Instant, views: &ViewReader) {
        let shown =
            current_indicator(views).map(|activity| (activity, WorkOwner::of(activity, views)));
        let percent = |activity: ActivityView| {
            (activity.percent).map_or_else(String::new, |percent| format!(" {percent}%"))
        };
        let logged = self.logged_work.take();
        let is_same_work = |logged: &LoggedWork| {
            shown.as_ref().is_some_and(|(activity, _)| {
                (activity.indicator, activity.since)
                    == (logged.activity.indicator, logged.activity.since)
            })
        };
        let continued = match logged {
            Some(logged) if !is_same_work(&logged) => {
                debug_log!(
                    "work",
                    "конец {:?}{}, {} мс: {}",
                    logged.activity.indicator,
                    percent(logged.activity),
                    now.saturating_duration_since(logged.shown_at).as_millis(),
                    logged.owner.text()
                );

                None
            }
            logged => logged,
        };
        let Some((activity, owner)) = shown else {
            return;
        };
        let shown_at = continued.as_ref().map_or(now, |logged| logged.shown_at);
        let is_known = (continued.as_ref())
            .is_some_and(|logged| (logged.activity, &logged.owner) == (activity, &owner));
        if !is_known {
            debug_log!(
                "work",
                "{} {:?}{}: {}",
                if continued.is_some() {
                    "смена"
                } else {
                    "начало"
                },
                activity.indicator,
                percent(activity),
                owner.text()
            );
        }
        self.logged_work = Some(LoggedWork {
            activity,
            owner,
            shown_at,
        });
    }
}
