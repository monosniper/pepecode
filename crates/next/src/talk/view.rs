use std::path::Path;

use crate::exec::{
    Key, One, Part,
    view::{AreaId, AreaRef},
};

/// Строка сообщения Claude: на месте строки статуса.
pub const LINE: AreaRef = AreaRef {
    part: Part::Talk,
    area: AreaId::Prompt,
};

/// Первый запрос разрешения словами для строки статуса; `None` - запросов нет.
pub struct Permit;

impl Key for Permit {
    type Pub = One<super::Talk>;
    type Id = ();
    type Value = Option<String>;
}

/// Стенограмма ли это: её текст ведёт чат, с клавиатуры он не правится.
pub fn is_script(path: &Path) -> bool {
    pepe_lib::chat::home().is_some_and(|home| path.starts_with(home))
}
