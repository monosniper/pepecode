use std::path::PathBuf;

use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    exec::{Reply, work::Answer},
    requirements::msg as need,
    system::{ChatEvent, ClipboardRead},
};

#[derive(Debug)]
pub enum ClaudeChatsMsg {
    /// Строка сообщения Claude; есть ли Claude Code, сначала спрашивается `Need`.
    OpenMessageLine,
    /// Ответ `Need` о Claude Code.
    ProgramChecked(Reply<need::RequirementAnswer>),
    /// Буфер обмена прочитан для строки `number`.
    Pasted(u64, ClipboardRead),
    /// Стенограмма нового чата в каталоге `root` создана или нет; `text` - его первое сообщение.
    TranscriptCreated {
        root: PathBuf,
        text: String,
        answer: Answer<Result<PathBuf, String>>,
    },
    /// Процесс чата `chat` сказал.
    Signal(u64, ChatEvent),
    /// Ответ на первый в очереди запрос разрешения.
    PermissionAnswered(bool),
    /// Сохранённые чаты списком в панели файлов.
    List,
    /// Сохранённые чаты прочитаны: стенограмма и первая реплика, свежие сверху.
    SavedChatsRead(Answer<Vec<(PathBuf, String)>>),
    /// Колесо над шапкой или подвалом панели файлов: листает список чатов, как над ним.
    Wheel((MouseScrollDelta, TouchPhase)),
}
