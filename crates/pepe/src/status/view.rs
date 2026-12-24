use std::time::Duration;

use pepe_ui::draw::parts::Tone;

use crate::exec::{
    AnyPublisher, ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{Activity, ActivityView, AreaId, AreaKey, WorkIndicators},
};

/// Сколько показывается один кадр вращающегося значка работы.
pub(crate) const SPINNER_INTERVAL: Duration = Duration::from_millis(120);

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

/// Строка ввода на месте строки статуса; курсор и выделение - в символах.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusInputView {
    pub label: String,
    pub text: String,
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
    /// Неподтверждённый текст IME.
    pub preedit: Option<(usize, usize)>,
}

/// Строка ввода, которую компонент показывает на месте строки статуса.
pub struct StatusInput;

impl ViewType for StatusInput {
    type Publisher = AnyPublisher;
    type Id = ComponentId;
    type Value = StatusInputView;
}

/// Открытая строка ввода на месте строки статуса.
pub fn open_input_line<'a>(views: &ViewReader<'a>) -> Option<&'a StatusInputView> {
    views
        .ids::<StatusInput>()
        .find_map(|id| views.read::<StatusInput>(id))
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
