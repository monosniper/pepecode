use std::path::PathBuf;

use super::view::ServerReply;
use crate::{
    config::view::Language,
    exec::{AskId, Asker, work::Answer},
};

/// Вопрос о тексте файла `revision`.
#[derive(Clone, Debug)]
pub struct Question {
    pub path: PathBuf,
    pub revision: u64,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Подсказка о месте: текст файла досылается серверу до вопроса.
    Hover((usize, usize)),
    /// Строение файла: вопрос ждёт, пока текст уйдёт серверу после паузы набора.
    Outline,
}

#[derive(Debug)]
pub enum ServersMsg {
    Signal(Language, ServerSignal),
    Outlined {
        path: PathBuf,
        revision: u64,
        answer: Answer<ServerReply>,
    },
    Ask(Question, Asker<super::Servers>),
    /// Вопрос снят спросившим.
    Withdrawn(AskId),
}

/// Что прислал процесс сервера сам.
#[derive(Debug)]
pub enum ServerSignal {
    /// Замечания к тексту `revision`: строка и текст.
    Problems {
        path: PathBuf,
        revision: u64,
        lines: Vec<(usize, String)>,
    },
    /// Процесс кончился.
    Lost,
}
