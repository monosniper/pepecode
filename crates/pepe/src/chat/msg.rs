//! Сообщения `Talk` (чаты Claude) и данные событий чата.

use std::{ffi::OsString, path::PathBuf};

use serde_json::Value;

use crate::app::ask::{Message, Ticket};
use crate::search::prompt::msg::Hit;

/// Сообщение чатам.
#[derive(Debug)]
pub(crate) enum TalkMsg {
    /// Ctrl+L: строка сообщения Claude.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "чаты спрятаны: их сочетания придут группой раскладки вместе с чатами"
        )
    )]
    Ask,
    /// Ответ по билету: строка сообщения.
    Answered(Ticket, crate::app::Answer),
    /// Поток чата стенограммы `script` запустил процесс либо не смог.
    Launched {
        script: PathBuf,
        launch: Result<Launch, String>,
    },
    /// Событие чата стенограммы; упавший поток - `Ended`.
    Update(PathBuf, ChatUpdate),
    /// Ответ на первый в очереди запрос разрешения.
    #[expect(
        dead_code,
        reason = "чаты спрятаны: их сочетания придут группой раскладки вместе с чатами"
    )]
    Permit(bool),
    /// Ctrl+Shift+L: сохранённые чаты списком.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "чаты спрятаны: их сочетания придут группой раскладки вместе с чатами"
        )
    )]
    List,
    /// Поток списка прочитал сохранённые чаты, свежие сверху; упал - пустой список.
    Chats(Vec<Hit>),
}

impl Message for TalkMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(TalkMsg::Answered(ticket, answer))
    }
}

/// Что произошло в чате.
#[derive(Debug)]
pub enum ChatUpdate {
    /// Текст, дописанный в стенограмму.
    Appended(String),
    /// Claude изменил файл по этому пути.
    FileEdited(PathBuf),
    /// Claude просит разрешения на вызов инструмента: номер запроса, вопрос для строки статуса
    /// и входные данные вызова, которые возвращаются с согласием.
    PermissionAsked(String, String, Value),
    /// Ход окончен.
    Done,
    /// Процесс завершился.
    Ended,
}

/// Готовый запуск чата: команда из настроек, её слова с полным путём программы и продолжается
/// ли записанная сессия.
#[derive(Debug)]
pub struct Launch {
    pub(crate) command: String,
    pub(crate) words: Vec<OsString>,
    pub(crate) resume: bool,
}
