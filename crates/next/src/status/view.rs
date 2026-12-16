use pepe_ui::paint::Tone;

use crate::exec::{
    Key, One, Part, Seen,
    view::{Activity, ActivityView, AreaId, AreaRef, Working},
};

pub const STATUS: AreaRef = AreaRef {
    part: Part::Status,
    area: AreaId::Status,
};

#[derive(Clone, Debug, PartialEq)]
pub struct NoticeView {
    pub text: String,
    pub tone: Tone,
}

/// Сообщение строки статуса; `None` - его нет.
pub struct Notice;

impl Key for Notice {
    type Pub = One<super::Status>;
    type Id = ();
    type Value = Option<NoticeView>;
}

/// Горящий знак: наша работа или чужой процесс, что началось раньше.
pub(crate) fn lit(seen: &Seen) -> Option<ActivityView> {
    let ours = seen.see::<Working>(&()).into_iter().flatten();
    let ours = ours.map(|&(sign, since)| ActivityView {
        sign,
        since,
        percent: None,
    });
    let others = seen.ids::<Activity>();
    let others = others.filter_map(|part| *seen.see::<Activity>(part)?);

    ours.chain(others).min_by_key(|it| it.since)
}
