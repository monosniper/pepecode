use pepe_ui::draw::pen::Tone;

use crate::exec::{
    AnyPublisher, ComponentId, SinglePublisher, ViewReader, ViewType,
    view::{Activity, ActivityView, AreaId, AreaRef, WorkIndicators},
};

pub const STATUS: AreaRef = AreaRef {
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
pub fn open_input_line<'a>(seen: &ViewReader<'a>) -> Option<&'a StatusInputView> {
    seen.ids::<StatusInput>()
        .find_map(|id| seen.read::<StatusInput>(id))
}

/// Показанный значок работы: наша работа или чужой процесс, что началось раньше.
pub(crate) fn current_indicator(seen: &ViewReader) -> Option<ActivityView> {
    let ours = seen.read::<WorkIndicators>(&()).into_iter().flatten();
    let ours = ours.map(|&(sign, since)| ActivityView {
        indicator: sign,
        since,
        percent: None,
    });
    let others = seen.ids::<Activity>();
    let others = others.filter_map(|part| *seen.read::<Activity>(part)?);

    ours.chain(others).min_by_key(|it| it.since)
}
