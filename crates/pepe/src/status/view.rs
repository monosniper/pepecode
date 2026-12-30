use std::time::{Duration, Instant};

use pepe_ui::draw::parts::Tone;

use crate::exec::{
    ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{AreaId, AreaKey, QueryWorks, WorkView, Works},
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

/// Сколько видно сообщение, которое не об ошибке.
pub(crate) const NOTICE_LIFETIME: Duration = Duration::from_secs(5);

/// Сколько видно уведомление о добавленном правиле языка.
pub(crate) const RULE_TOAST_TIME: Duration = Duration::from_secs(8);

/// Сообщение строки статуса; `None`, если его нет.
pub struct Notice;

impl ViewType for Notice {
    type Publisher = SinglePublisher<super::Status>;
    type Id = ();
    type Value = Option<NoticeView>;
}

/// Идущие работы: запросы редактора и то, за чем компоненты следят сами.
pub(super) fn works<'a>(views: &'a ViewReader) -> impl Iterator<Item = &'a WorkView> + 'a {
    let query_works = views.read::<QueryWorks>(&()).into_iter().flatten();
    let own_works = views.ids::<Works>();
    let own_works = own_works.filter_map(|component| views.read::<Works>(component));

    query_works.chain(own_works.flatten())
}

/// Работа, которую показывает строка состояния: самая важная, а из равных - начавшаяся раньше.
pub(crate) fn shown_work(views: &ViewReader) -> Option<WorkView> {
    works(views)
        .min_by_key(|work| (work.rank, work.since))
        .copied()
}
