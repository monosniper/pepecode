use crate::exec::{
    Part,
    view::{AreaId, AreaRef},
};

pub const FRAME: AreaRef = AreaRef {
    part: Part::Layout,
    area: AreaId::Frame,
};
/// Строка ввода над редактором.
pub const PROMPT: AreaRef = AreaRef {
    part: Part::Search,
    area: AreaId::Prompt,
};
