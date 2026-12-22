use std::path::Path;

use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    view::{AreaId, AreaKey},
};

/// Строка сообщения Claude: на месте строки статуса.
pub const MESSAGE_LINE: AreaKey = AreaKey {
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
    pepe_lib::chat::transcripts_dir().is_some_and(|home| path.starts_with(home))
}
