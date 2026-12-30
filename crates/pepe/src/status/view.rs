use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use pepe_ui::{
    draw::parts::{StatusPart, Tone},
    text::{UiText, Wording},
};

use super::msg::Notice;
use crate::{
    exec::{
        AnyPublisher, ComponentId, SinglePublisher, ViewReader, ViewType,
        view::{AreaId, AreaKey, QueryWorks, WorkView, Works},
    },
    panes::view::current_text,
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

pub const TOASTS_AREA: AreaKey = AreaKey {
    component: ComponentId::Status,
    area: AreaId::Toasts,
};

#[derive(Clone, Debug, PartialEq)]
pub struct NoticeView {
    pub text: Wording,
    pub tone: Tone,
    /// Подпись подробностей, если они есть: их открывает нажатие на сообщение.
    pub detail: Option<UiText>,
}

/// Сколько видно сообщение, которое не об ошибке.
pub(crate) const NOTICE_LIFETIME: Duration = Duration::from_secs(5);

/// Где показать сообщение и сколько.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Placement {
    /// Уведомлением, пока его не закроют: от пользователя ждут решения.
    Toast,
    /// В строке, пока не пройдёт это время.
    Bar(Duration),
    /// В строке, пока пользователь не возьмётся за другое.
    BarUntilInput,
}

pub(super) fn placement(notice: &Notice) -> Placement {
    match notice.tone {
        _ if !notice.actions.is_empty() => Placement::Toast,
        Tone::Plain | Tone::Done => Placement::Bar(NOTICE_LIFETIME),
        Tone::Warning | Tone::Error => Placement::BarUntilInput,
    }
}

/// Сообщение строки статуса; `None`, если его нет.
pub struct BarNotice;

impl ViewType for BarNotice {
    type Publisher = SinglePublisher<super::Status>;
    type Id = ();
    type Value = Option<NoticeView>;
}

/// О чём сведения: о файле, пока он показан, или обо всём окне.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StatusSubject {
    File(PathBuf),
    Window,
}

/// Сведения для строки состояния, которые публикует компонент. Слова и место у них готовы: строка
/// не знает, откуда они взялись.
pub struct StatusParts;

impl ViewType for StatusParts {
    type Publisher = AnyPublisher;
    type Id = (ComponentId, StatusSubject);
    type Value = Vec<StatusPart>;
}

/// Важность постоянного сообщения, по убыванию.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StandingRank {
    /// Важнее всех сообщений: видно, пока длится.
    AboveNotices,
    /// Видно, когда других сообщений нет.
    BelowNotices,
}

/// Состояние, о котором строка говорит, пока оно длится.
#[derive(Clone, Debug, PartialEq)]
pub struct StandingNoticeView {
    pub rank: StandingRank,
    pub tone: Tone,
    pub text: Wording,
}

/// Постоянное сообщение компонента; вида нет, пока говорить не о чем.
pub struct StandingNotice;

impl ViewType for StandingNotice {
    type Publisher = AnyPublisher;
    type Id = ComponentId;
    type Value = StandingNoticeView;
}

/// Сведения о показанном файле и об окне вместе с тем, кто их публикует.
pub(crate) fn shown_parts<'a>(
    views: &ViewReader<'a>,
) -> impl Iterator<Item = (ComponentId, &'a StatusPart)> {
    let (views, file) = (*views, current_text(views));
    let ids = views
        .ids::<StatusParts>()
        .filter(move |(_, subject)| match subject {
            StatusSubject::File(path) => Some(path) == file,
            StatusSubject::Window => true,
        });

    ids.flat_map(move |id| {
        let parts = views.read::<StatusParts>(id).into_iter().flatten();

        parts.map(|part| (id.0, part))
    })
}

/// Показанная часть строки на месте `slot`.
#[cfg(test)]
pub(crate) fn shown_part<'a>(
    views: &ViewReader<'a>,
    slot: pepe_ui::draw::parts::StatusSlot,
) -> Option<&'a StatusPart> {
    let mut parts = shown_parts(views);

    parts.find_map(|(_, part)| (part.slot == slot).then_some(part))
}

/// Самое важное постоянное сообщение.
pub(super) fn standing_notice(views: &ViewReader) -> Option<StandingNoticeView> {
    let notices = views.ids::<StandingNotice>();
    let notices = notices.filter_map(|id| views.read::<StandingNotice>(id));

    notices.min_by_key(|notice| notice.rank).cloned()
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
        .cloned()
}
