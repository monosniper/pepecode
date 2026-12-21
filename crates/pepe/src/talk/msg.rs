use std::path::PathBuf;

use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    exec::{Reply, work::Answer},
    need::msg as need,
    system::{ChatEvent, ClipboardRead},
};

#[derive(Debug)]
pub enum TalkMsg {
    /// Строка сообщения Claude; есть ли Claude Code, сначала спрашивается `Need`.
    Ask,
    /// Ответ `Need` о Claude Code.
    Present(Reply<need::Answer>),
    /// Буфер обмена прочитан для строки `number`.
    Pasted(u64, ClipboardRead),
    /// Стенограмма нового чата в каталоге `root` создана или нет; `text` - его первое сообщение.
    Made {
        root: PathBuf,
        text: String,
        answer: Answer<Result<PathBuf, String>>,
    },
    /// Процесс чата `chat` сказал.
    Said(u64, ChatEvent),
    /// Ответ на первый в очереди запрос разрешения.
    Permit(bool),
    /// Сохранённые чаты списком в панели файлов.
    List,
    /// Сохранённые чаты прочитаны: стенограмма и первая реплика, свежие сверху.
    Chats(Answer<Vec<(PathBuf, String)>>),
    /// Колесо над шапкой или подвалом панели файлов: листает список чатов, как над ним.
    Wheel((MouseScrollDelta, TouchPhase)),
}
