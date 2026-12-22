use std::time::Duration;

use pepe_ui::draw::parts::Tone;

use crate::exec::{
    AnyPublisher, ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{Activity, ActivityView, AreaId, AreaKey, WorkIndicators},
};

/// Время одного кадра вращающегося значка работы.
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

/// Сообщение строки статуса; `None` - его нет.
pub struct Notice;

impl ViewType for Notice {
    type Publisher = SinglePublisher<super::Status>;
    type Id = ();
    type Value = Option<NoticeView>;
}

/// Строка ввода на месте строки статуса: подпись и поле с курсором и выделением в символах.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusInputView {
    pub label: String,
    pub text: String,
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
}

/// Строка ввода на месте строки статуса от того, чья она.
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

/// Показанный значок работы: наша работа или чужой процесс, что началось раньше.
pub(crate) fn current_indicator(views: &ViewReader) -> Option<ActivityView> {
    let works = views.read::<WorkIndicators>(&()).into_iter().flatten();
    let works = works.map(|&(indicator, since)| ActivityView {
        indicator,
        since,
        percent: None,
    });
    let others = views.ids::<Activity>();
    let others = others.filter_map(|part| *views.read::<Activity>(part)?);

    works.chain(others).min_by_key(|it| it.since)
}
