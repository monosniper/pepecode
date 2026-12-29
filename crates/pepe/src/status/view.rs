use std::time::{Duration, Instant};

use pepe_ui::{
    draw::parts::Tone,
    text::{UiText, t},
};

use crate::exec::{
    ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{Activity, ActivityView, AreaId, AreaKey, WorkIndicator, WorkIndicators},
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

/// Идущие работы: редактора и чужих процессов.
pub(super) fn works<'a>(views: &'a ViewReader) -> impl Iterator<Item = ActivityView> + 'a {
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

    own_works.chain(other_activities)
}

/// Какой значок работы показан: начавшейся раньше всех.
pub(crate) fn current_indicator(views: &ViewReader) -> Option<ActivityView> {
    works(views).min_by_key(|it| it.since)
}

/// Подпись идущей работы.
pub(crate) fn work_label(indicator: WorkIndicator) -> &'static str {
    t(match indicator {
        WorkIndicator::Opening => UiText::WorkOpening,
        WorkIndicator::Listing => UiText::WorkListing,
        WorkIndicator::Saving => UiText::WorkSaving,
        WorkIndicator::Formatting => UiText::WorkFormatting,
        WorkIndicator::ChoosingFolder => UiText::WorkChoosing,
        WorkIndicator::ChoosingFile => UiText::WorkChoosingFile,
        WorkIndicator::Searching => UiText::WorkSearching,
        WorkIndicator::Replacing => UiText::WorkReplacing,
        WorkIndicator::SavingSettings => UiText::WorkSavingSettings,
        WorkIndicator::LoadingBranches => UiText::WorkBranching,
        WorkIndicator::PreparingReview => UiText::WorkViewing,
        WorkIndicator::SwitchingBranch => UiText::WorkSwitching,
        WorkIndicator::Pushing => UiText::WorkPushing,
        WorkIndicator::Fetching => UiText::WorkFetching,
        WorkIndicator::Merging => UiText::WorkMerging,
        WorkIndicator::Committing => UiText::WorkCommitting,
        WorkIndicator::PullingLfs => UiText::WorkPullingLfs,
        WorkIndicator::Connecting => UiText::WorkConnecting,
        WorkIndicator::QueryingServer => UiText::WorkDefining,
        WorkIndicator::InstallingServer => UiText::WorkProviding,
        WorkIndicator::ScanningProject => UiText::WorkIndexing,
        WorkIndicator::IndexingUsages => UiText::WorkReferencing,
        WorkIndicator::ReadingVideoFrame => UiText::WorkReadingVideoFrame,
        WorkIndicator::Moving => UiText::WorkMoving,
        WorkIndicator::Copying => UiText::WorkCopying,
        WorkIndicator::CheckingEnvironment => UiText::WorkCheckingEnvironment,
        WorkIndicator::Installing => UiText::WorkInstalling,
    })
}
