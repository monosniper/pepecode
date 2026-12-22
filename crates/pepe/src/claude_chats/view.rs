use std::path::Path;

use crate::exec::{
    ComponentId, SinglePublisher, ViewType,
    view::{AreaId, AreaKey},
};

/// Строка сообщения Claude; показывается на месте строки статуса.
pub const MESSAGE_LINE: AreaKey = AreaKey {
    component: ComponentId::ClaudeChats,
    area: AreaId::InputLine,
};

/// Текст первого запроса разрешения для строки статуса; `None` - запросов нет.
pub struct PermissionRequest;

impl ViewType for PermissionRequest {
    type Publisher = SinglePublisher<super::ClaudeChats>;
    type Id = ();
    type Value = Option<String>;
}

/// Лежит ли `path` в каталоге стенограмм. Их текст пишет чат, с клавиатуры он не правится.
pub fn is_transcript(path: &Path) -> bool {
    pepe_lib::chat::transcripts_dir().is_some_and(|dir| path.starts_with(dir))
}
