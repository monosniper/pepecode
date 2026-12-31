use std::{ffi::OsString, ops::Range, path::PathBuf, sync::Arc};

use lsp_types::{CodeAction, TypeHierarchyItem};
use pepe_core::{Indentation, TextPosition};
use pepe_lib::{
    diag::Problem,
    infra::failure::Failure,
    lsp::{LocationKind, Program, SignatureTrigger},
};

use crate::{
    exec::{QuestionId, Reply, Responder, work::Answer},
    requirements,
    system::{ServerAnswer, ServerEvent, ServerReply},
};

/// Вопрос серверам.
#[derive(Clone, Debug)]
pub enum Question {
    Text(ServerQuestion),
    ProjectSymbols(ProjectSymbolsQuestion),
}

impl From<ServerQuestion> for Question {
    fn from(question: ServerQuestion) -> Self {
        Question::Text(question)
    }
}

impl From<ProjectSymbolsQuestion> for Question {
    fn from(question: ProjectSymbolsQuestion) -> Self {
        Question::ProjectSymbols(question)
    }
}

/// Какие символы проекта подходят под набранное `typed_text`. Отвечает готовый процесс с командой
/// `server`; открытый текст ему не нужен.
#[derive(Clone, Debug)]
pub struct ProjectSymbolsQuestion {
    pub server: Program,
    pub typed_text: String,
}

/// Вопрос о тексте `revision` файла `path`; позиции в строках - в символах.
#[derive(Clone, Debug)]
pub struct ServerQuestion {
    pub path: PathBuf,
    pub revision: u64,
    pub kind: QuestionKind,
}

/// Что спрашивают. Перед вопросом о месте серверу отправляется нынешний текст файла.
#[derive(Clone, Debug, PartialEq)]
pub enum QuestionKind {
    /// Места определения, реализаций или использований. Такой вопрос запускает отложенный сервер и
    /// ждёт, пока сервер устанавливается, запускается и впервые читает проект.
    Locations(LocationKind, TextPosition),
    /// Места определения слова под указателем; отвечает только сервер, который прочёл проект.
    Target(TextPosition),
    /// Подсказка о слове; отвечает только сервер, который прочёл проект.
    Hover(TextPosition),
    /// Символы проекта с этим именем или похожим. Отвечает только сервер, который прочёл проект.
    Symbols(String),
    /// Варианты дополнения.
    Complete(TextPosition),
    /// Параметры вызова.
    Signature(SignatureTrigger, TextPosition),
    /// Исправления у места и замечания сервера, которые его накрывают.
    Fixes(Vec<Problem>, TextPosition),
    /// Что сервер переименует в этом месте. Запускает и ждёт сервер так же, как вопрос о местах.
    PrepareRename(TextPosition),
    /// Правки всех файлов, которые дадут имени в этом месте имя `new_name`. Перед вопросом сервер
    /// узнаёт нынешние тексты всех открытых файлов.
    Rename { at: TextPosition, new_name: String },
    /// Правки, которые форматируют текст или его строки `lines`. Если сервер части не форматирует,
    /// он форматирует весь текст.
    Format {
        lines: Option<Range<usize>>,
        indentation: Indentation,
    },
    /// Правки исправления, которое сервер прислал без них.
    Resolve(Box<CodeAction>),
    /// Подсказки в коде для диапазона строк. Вопрос ждёт, пока сервер узнает нынешний текст.
    Inlays(Range<usize>),
    /// Иерархия типов проекта. Отвечает сервер языка файла `path`; текст ему не отправляется.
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

/// Ответ. На отменённый вопрос не отвечают, при сбросе `Servers` приходит `Reply::ServiceReset`.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerResponse {
    /// Сохранённый ответ; если свежий отличается, он придёт следом. Отказ следом значит, что
    /// свежего не будет, а сохранённый остаётся в силе.
    Cached(TextAnswer),
    Fresh(TextAnswer),
    Refused(NoAnswerReason),
}

/// Ответ сервера о тексте `revision`, а о символах проекта - с ревизией 0; позиции в строках - в
/// единицах UTF-16.
#[derive(Clone, Debug, PartialEq)]
pub struct TextAnswer {
    pub revision: u64,
    /// Текст ушёл серверу незадолго до вопроса, и он мог его ещё не прочесть: пустой ответ не
    /// значит, что показывать нечего.
    pub is_text_recent: bool,
    pub answer: Arc<ServerAnswer>,
}

/// Почему ответа нет.
#[derive(Clone, Debug, PartialEq)]
pub enum NoAnswerReason {
    /// У языка нет сервера, или у файла нет языка.
    NoServer,
    /// Окно без проекта: серверы в нём не запускаются.
    NoProject,
    /// Сервер ещё готовится, читает проект или отложен до просьбы.
    NotReady,
    /// Сервер не поддерживает такие вопросы.
    Unable,
    /// После набранного символа сервер параметры вызова не показывает.
    NotTrigger,
    /// Текст уже другой или закрыт: вопрос задают заново.
    Stale,
    /// Сервер ответил отказом; что он сказал - в подробностях.
    Failed(Failure),
    /// Сервер остановился, не ответив.
    Died,
}

#[derive(Debug)]
pub enum ServersMsg {
    Ask(ServerQuestion, Responder<super::Servers>),
    AskProjectSymbols(ProjectSymbolsQuestion, Responder<super::Servers>),
    /// Вопрос отменён спросившим.
    Withdrawn(QuestionId),
    /// Открывается ли чужой код: тогда у серверов должны быть настройки для просмотра.
    Review(bool),
    /// В открытом каталоге появились зависимости, которых запущенные серверы не прочитали: они
    /// запускаются заново.
    Restart,
    /// Можно ли ставить сервер модуля.
    RequirementAnswered(usize, Reply<requirements::msg::RequirementAnswer>),
    /// Команда сервера модуля готова или не нашлась.
    ProgramFound(usize, Answer<Result<Vec<OsString>, Failure>>),
    ProcessEvent(Program, ServerEvent),
    /// Структура или токены текста `revision`.
    TextInfoReceived {
        path: PathBuf,
        revision: u64,
        answer: Answer<ServerReply>,
    },
}
