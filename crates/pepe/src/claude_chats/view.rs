use std::path::Path;

use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    view::{AreaId, AreaRef},
};

/// Строка сообщения Claude: на месте строки статуса.
pub const MESSAGE_LINE: AreaRef = AreaRef {
    component: ComponentId::ClaudeChats,
    area: AreaId::InputLine,
};

/// Первый запрос разрешения словами для строки статуса; `None` - запросов нет.
pub struct PermissionRequest;

impl ViewType for PermissionRequest {
    type Publisher = SinglePublisher<super::ClaudeChats>;
    type Id = ();
    type Value = Option<String>;
}

/// Стенограмма ли это: её текст ведёт чат, с клавиатуры он не правится.
pub fn is_transcript(path: &Path) -> bool {
    pepe_lib::chat::home().is_some_and(|home| path.starts_with(home))
}
