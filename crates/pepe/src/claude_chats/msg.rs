use std::path::PathBuf;

use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    exec::{Reply, work::Answer},
    requirements::msg::RequirementAnswer,
    system::{ChatEvent, ClipboardRead},
};

#[derive(Debug)]
pub enum ClaudeChatsMsg {
    /// Открыть строку сообщения Claude, если `Requirements` подтвердит, что Claude Code установлен.
    OpenMessageLine,
    /// Ответ `Requirements` о Claude Code.
    RequirementAnswered(Reply<RequirementAnswer>),
    /// Содержимое буфера обмена для строки сообщения с этим номером.
    Pasted(u64, ClipboardRead),
    /// Создалась ли стенограмма нового чата в каталоге `root`; `text` - его первое сообщение.
    TranscriptCreated {
        root: PathBuf,
        text: String,
        answer: Answer<Result<PathBuf, String>>,
    },
    /// Событие процесса чата с этим номером.
    ProcessEvent(u64, ChatEvent),
    /// Ответ на первый в очереди запрос разрешения.
    PermissionAnswered(bool),
    /// Показать сохранённые чаты списком в панели файлов.
    List,
    /// Сохранённые чаты прочитаны: стенограмма и первая реплика, свежие сверху.
    SavedChatsRead(Answer<Result<Vec<(PathBuf, String)>, String>>),
    /// Колесо над шапкой или подвалом панели файлов прокручивает список чатов, как и над самим
    /// списком.
    Wheel((MouseScrollDelta, TouchPhase)),
}
