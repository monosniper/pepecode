use std::{ffi::OsString, ops::Range, path::PathBuf, sync::Arc};

use lsp_types::{CodeAction, TypeHierarchyItem};
use pepe_core::TextPosition;
use pepe_lib::{
    diag::Problem,
    lsp::{LocationKind, Program, SignatureTrigger},
};

use crate::{
    exec::{QuestionId, Reply, Responder, work::Answer},
    requirements,
    system::{ServerAnswer, ServerEvent, ServerReply},
};

/// Вопрос о тексте `revision` файла `path`; места в нём - в символах.
#[derive(Clone, Debug)]
pub struct ServerQuestion {
    pub path: PathBuf,
    pub revision: u64,
    pub kind: QuestionKind,
}

/// Что спрашивают. Вопрос о месте сначала досылает серверу текст файла.
#[derive(Clone, Debug, PartialEq)]
pub enum QuestionKind {
    /// Места определения, реализаций или использований. Поднимает сервер, который ждёт просьбы, и
    /// ждёт, пока сервер ставится, запускается и впервые читает проект.
    Locations(LocationKind, TextPosition),
    /// Места определения слова под указателем: ответ - только от сервера, прочитавшего проект.
    Target(TextPosition),
    /// Подсказка о слове: так же.
    Hover(TextPosition),
    /// Варианты дополнения.
    Complete(TextPosition),
    /// Параметры вызова.
    Signature(SignatureTrigger, TextPosition),
    /// Исправления у места; с замечаниями сервера, которые его накрывают.
    Fixes(Vec<Problem>, TextPosition),
    /// Правки исправления, которое пришло без них.
    Resolve(Box<CodeAction>),
    /// Подсказки в коде строк: вопрос ждёт, пока сервер узнает текст, и задаётся о тексте, который
    /// он узнал.
    Inlays(Range<usize>),
    /// Иерархия типов проекта; сервер языка файла `path`, текст ему не досылается.
    TypeHierarchy(HierarchyRequest),
}

/// Шаг иерархии типов.
#[derive(Clone, Debug, PartialEq)]
pub enum HierarchyRequest {
    /// Структура любого файла проекта.
    Outline(PathBuf),
    /// Тип, чьё имя в этом месте файла; позиция - в единицах UTF-16, как её назвал сервер.
    Prepare(PathBuf, TextPosition),
    Supertypes(Box<TypeHierarchyItem>),
    Subtypes(Box<TypeHierarchyItem>),
}

/// Ответ. Отменённому вопросу не отвечают, сброс `Servers` - `Reply::ServiceReset`.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerResponse {
    /// Сохранённый ответ; свежий - следом, если он другой. Отказ следом значит, что свежего не
    /// будет: показанного он не убирает.
    Cached(TextAnswer),
    Fresh(TextAnswer),
    Refused(NoAnswerReason),
}

/// Ответ сервера о тексте `revision`; позиции в строках - в единицах UTF-16.
#[derive(Clone, Debug, PartialEq)]
pub struct TextAnswer {
    pub revision: u64,
    pub found: Arc<ServerAnswer>,
}

/// Почему ответа нет.
#[derive(Clone, Debug, PartialEq)]
pub enum NoAnswerReason {
    /// У языка нет сервера, или у файла нет языка.
    NoServer,
    /// Сервер ещё готовится, читает проект или ждёт просьбы поднять его.
    NotReady,
    /// Сервер такого не умеет.
    Unable,
    /// Набранный символ параметров вызова не спрашивает.
    NotTrigger,
    /// Текст уже другой или закрыт: вопрос задают заново.
    Stale,
    /// Сервер ответил отказом: его слова для пользователя.
    Failed(String),
    /// Сервер остановился, не ответив.
    Died,
}

#[derive(Debug)]
pub enum ServersMsg {
    Ask(ServerQuestion, Responder<super::Servers>),
    /// Вопрос отменён спросившим.
    Withdrawn(QuestionId),
    /// Окно просмотра чужого кода: настройки серверов - для него.
    Review,
    /// Можно ли ставить сервер модуля.
    RequirementAnswered(usize, Reply<requirements::msg::RequirementAnswer>),
    /// Команда сервера модуля готова или не нашлась.
    ProgramFound(usize, Answer<Result<Vec<OsString>, String>>),
    ProcessEvent(Program, ServerEvent),
    /// Структура или токены текста `revision`.
    TextInfoReceived {
        path: PathBuf,
        revision: u64,
        answer: Answer<ServerReply>,
    },
}
