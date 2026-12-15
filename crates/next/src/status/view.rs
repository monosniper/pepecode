use pepe_ui::paint::Tone;

use crate::exec::{
    Key, One, Part,
    view::{AreaId, AreaRef},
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
