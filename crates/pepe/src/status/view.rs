use std::time::{Duration, Instant};

use pepe_ui::draw::parts::Tone;

use crate::exec::{
    ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{Activity, ActivityView, AreaId, AreaKey, WorkIndicators},
};

/// Сколько показывается один кадр вращающегося значка работы.
pub(crate) const SPINNER_INTERVAL: Duration = Duration::from_millis(120);

/// Номер кадра вращения в момент `now` у значка, показанного в момент `since`.
pub(crate) fn spinner_frame(since: Instant, now: Instant) -> u32 {
    let elapsed = now.saturating_duration_since(since);

    (elapsed.as_millis() / SPINNER_INTERVAL.as_millis()) as u32
}

/// Когда сменится кадр вращения, который виден в момент `now`.
pub(crate) fn next_spinner_frame(since: Instant, now: Instant) -> Instant {
    since + SPINNER_INTERVAL * (spinner_frame(since, now) + 1)
}

pub const STATUS_AREA: AreaKey = AreaKey {
    component: ComponentId::Status,
    area: AreaId::Status,
};

#[derive(Clone, Debug, PartialEq)]
pub struct NoticeView {
    pub text: String,
    pub tone: Tone,
}

/// Сообщение строки статуса; `None`, если его нет.
pub struct Notice;

impl ViewType for Notice {
    type Publisher = SinglePublisher<super::Status>;
    type Id = ();
    type Value = Option<NoticeView>;
}

/// Какой значок работы показан: из работ редактора и чужих процессов - начавшаяся раньше всех.
pub(crate) fn current_indicator(views: &ViewReader) -> Option<ActivityView> {
    let own_works = views.read::<WorkIndicators>(&()).into_iter().flatten();
    let own_works = own_works.map(|&(indicator, since)| ActivityView {
        indicator,
        since,
        percent: None,
        can_stop: false,
    });
    let other_activities = views.ids::<Activity>();
    let other_activities =
        other_activities.filter_map(|component| *views.read::<Activity>(component)?);

    own_works.chain(other_activities).min_by_key(|it| it.since)
}
