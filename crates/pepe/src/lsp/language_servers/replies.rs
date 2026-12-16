//! Сообщение языкового сервера: замечания - `Diag`, ход индексации или ответ на запрос
//! редактора - разобранным по виду ответом, который маршрутизатор передаёт его месту.

use std::{ops::Range, path::PathBuf};

use lsp_types::{
    CodeAction, CodeActionOrCommand, CompletionResponse, DocumentSymbolResponse, Hover,
    InitializedParams, InlayHint, PublishDiagnosticsParams, SemanticTokensResult, SignatureHelp,
    notification::{Initialized, Notification, PublishDiagnostics},
    request::{
        CodeActionRequest, CodeActionResolveRequest, Completion, DocumentSymbolRequest,
        GotoDefinition, HoverRequest, Initialize, InlayHintRequest, SemanticTokensFullRequest,
        SignatureHelpRequest,
    },
};
use pepe_core::Cursor;
use serde_json::Value;

use super::{PendingRequest, Places, ProgressUpdate, Servers, Service};
use crate::{
    app::Fx,
    lang::{
        diag::msg::DiagMsg,
        nav::{code_nav::Step, msg::NavMsg},
    },
    lsp::msg::{ServersAnswer, Why, WordSpan},
    text::{Phrase, Text, t},
};
use pepe_lib::{
    lang::semantic_tokens::{self, Token},
    lsp::{
        self,
        abilities::{legend, offers_hierarchy},
        places,
        problems::problems,
    },
};

/// Что пришло от сервера.
pub(super) enum Reply {
    /// Сменилась подпись хода индексации.
    Progress,
    /// Сменилась работа сервера; `true` - первый скан закончился.
    Rested(bool),
    /// Ответ на запрос.
    Answer(Answer),
}

/// Ответ сервера на запрос редактора: файл, номер его текста и разобранный итог.
pub(super) enum Answer {
    /// Сервер готов: открытые файлы уходят ему.
    Started,
    /// Сервер не начал работу: он остановлен и ждёт Ctrl+B.
    Refused(String),
    /// Есть ли определение у слова под указателем.
    Target(PathBuf, u64, (usize, usize, usize), bool),
    Completed(PathBuf, u64, Option<CompletionResponse>),
    Info((PathBuf, u64, WordSpan), Option<Hover>),
    Tokens(PathBuf, u64, Vec<Token>),
    Symbols(PathBuf, u64, Option<DocumentSymbolResponse>),
    Fixes((PathBuf, u64, Cursor), Vec<CodeActionOrCommand>),
    Resolved(PathBuf, u64, Option<Box<CodeAction>>),
    Inlays((PathBuf, u64, Range<usize>), Vec<InlayHint>),
    Signature((PathBuf, u64, Cursor), Option<SignatureHelp>),
    Hierarchy(Step, Value),
    /// Места: файл и номер его текста, вид мест и место вопроса.
    Places(
        (PathBuf, u64),
        (Places, Cursor),
        Result<Vec<(PathBuf, usize, usize)>, String>,
    ),
}

impl Servers {
    /// Сообщение `message` сервера с номером запуска `id`; `None` - показывать нечего. Ответ на
    /// вопрос по билету уходит спросившему сразу.
    pub(super) fn message(
        &mut self,
        id: u64,
        mut message: Value,
        fx: &mut Fx<Servers>,
    ) -> Option<Reply> {
        self.settle(fx);
        self.by_id(id)?;
        let method = message.get("method").and_then(Value::as_str);
        if method == Some(PublishDiagnostics::METHOD) {
            let params = message.get_mut("params").map(Value::take);
            match serde_json::from_value::<PublishDiagnosticsParams>(params.unwrap_or_default()) {
                Ok(params) => diagnosed(id, params, fx),
                Err(error) => log!("замечания не по протоколу: {error}"),
            }
            return None;
        }
        if method.is_some() {
            let progress = self.progress(id, &message);
            self.ask_wanted();
            // Знаки у методов всех текстов пересчитываются один раз - когда первый скан
            // закончился.
            if let Some(Reply::Rested(true)) = progress {
                fx.to(NavMsg::ServersReady);
            }
            return progress;
        }
        let (command, service) = self.by_id(id)?;
        let number = message.get("id").and_then(Value::as_u64);
        // Ответ из кэша оставляет вопрос ждать свежего ответа сервера; свежий, совпавший
        // с показанным из кэша, не показывается снова: право второго ответа - отказ.
        let show = service.server.should_show(&message);
        let asked = match message.get(crate::lsp::cached::MARK).is_some() {
            true => number.and_then(|number| service.asked.get(&number).cloned()),
            false => number.and_then(|number| service.asked.remove(&number)),
        }?;
        let key = (id, number.unwrap_or_default());
        if !show {
            if let Some(fresh) = self.freshers.remove(&key) {
                fx.answer(fresh, ServersAnswer::Refused(Why::Gone));
            }
            return Some(Reply::Rested(false));
        }
        let failure = message.get("error").map(|error| {
            let reason =
                (error.get("message").and_then(Value::as_str)).unwrap_or(t(Text::NoExplanation));

            Phrase::ServerSays(&reason).to_string()
        });
        let result = (message.get_mut("result").map(Value::take)).unwrap_or_default();
        if let (PendingRequest::Start, Some(failure)) = (&asked, &failure) {
            self.refused(&command);
            return Some(Reply::Answer(Answer::Refused(failure.clone())));
        }
        let (_, service) = self.by_id(id)?;
        let answer = answer(service, asked, failure, result);
        self.ask_wanted();
        let asker = (self.askers.remove(&key)).or_else(|| self.freshers.remove(&key));
        let Some(asker) = asker else {
            return answer.map(Reply::Answer);
        };
        Self::tell(asker, answer, fx);

        None
    }

    /// Уведомление сервера `id` о ходе работы.
    fn progress(&mut self, id: u64, message: &Value) -> Option<Reply> {
        let (_, service) = self.by_id(id)?;
        let progress = lsp::progress(message);
        let token = lsp::progress_token(message);
        let scanning = service.scanning();
        let kind = progress.as_ref().map(|(kind, _)| *kind);
        let update = service.indexing.note(kind);
        let share = progress.and_then(|(_, done)| done);
        service.indexing.note_share(kind.as_ref(), token, share);
        let done = service.indexing.share();
        let busy = service.indexing.busy();
        match update {
            // Ход работы: меняется только доля в подписи, и кадр - только если она другая.
            ProgressUpdate::Report => {
                return self.note_indexed(done, busy).then_some(Reply::Progress);
            }
            ProgressUpdate::Other => return None,
            ProgressUpdate::Changed => {}
        }
        let ready = scanning && !service.scanning();
        self.note_indexed(done, busy);

        Some(Reply::Rested(ready))
    }
}

/// Замечания `params` сервера с номером запуска `server` - `Diag`; файл не по адресу -
/// отброшены.
fn diagnosed(server: u64, params: PublishDiagnosticsParams, fx: &mut Fx<Servers>) {
    let Some(file) = lsp::path(params.uri.as_str()) else {
        return;
    };
    let problems = problems(params.diagnostics);
    fx.to(DiagMsg::Diagnosed {
        server,
        file,
        problems,
    });
}

/// Ответ `result` (или отказ `failure`) на запрос `asked`.
fn answer(
    service: &mut Service,
    asked: PendingRequest,
    failure: Option<String>,
    result: Value,
) -> Option<Answer> {
    let ok = failure.is_none();
    let why = failure.clone().unwrap_or_default();
    Some(match asked {
        PendingRequest::Start => {
            started(service, result);
            Answer::Started
        }
        PendingRequest::Target(file, revision, word) => {
            let places = lsp::locations(lsp::parse::<GotoDefinition>(result).flatten());
            Answer::Target(file, revision, word, ok && !places.is_empty())
        }
        PendingRequest::Complete(..) if !ok => {
            log!("дополнение: {why}");
            return None;
        }
        PendingRequest::Complete(file, revision) => {
            Answer::Completed(file, revision, lsp::parse::<Completion>(result).flatten())
        }
        PendingRequest::Info(file, revision, word) => {
            let hover = ok
                .then(|| lsp::parse::<HoverRequest>(result))
                .flatten()
                .flatten();
            Answer::Info((file, revision, word), hover)
        }
        PendingRequest::Tokens(..) if !ok => {
            log!("семантическая подсветка: {why}");
            return None;
        }
        PendingRequest::Tokens(file, revision) => {
            let data = match lsp::parse::<SemanticTokensFullRequest>(result).flatten() {
                Some(SemanticTokensResult::Tokens(tokens)) => tokens.data,
                Some(SemanticTokensResult::Partial(part)) => part.data,
                None => Vec::new(),
            };
            let tokens = semantic_tokens::decode(&data, &service.legend);
            Answer::Tokens(file, revision, tokens)
        }
        PendingRequest::Symbols(..) if !ok => {
            log!("структура файла: {why}");
            return None;
        }
        PendingRequest::Symbols(file, revision) => {
            let symbols = lsp::parse::<DocumentSymbolRequest>(result).flatten();
            Answer::Symbols(file, revision, symbols)
        }
        PendingRequest::Fixes(..) | PendingRequest::Resolved(..) if !ok => {
            log!("быстрые исправления: {why}");
            return None;
        }
        PendingRequest::Fixes(file, revision, at) => {
            let actions = lsp::parse::<CodeActionRequest>(result).flatten();
            Answer::Fixes((file, revision, at), actions.unwrap_or_default())
        }
        PendingRequest::Resolved(file, revision) => {
            let action = lsp::parse::<CodeActionResolveRequest>(result);
            Answer::Resolved(file, revision, action.map(Box::new))
        }
        PendingRequest::Inlays(..) if !ok => {
            log!("подсказки в коде: {why}");
            return None;
        }
        PendingRequest::Inlays(file, revision, lines) => {
            let hints = lsp::parse::<InlayHintRequest>(result).flatten();
            Answer::Inlays((file, revision, lines), hints.unwrap_or_default())
        }
        PendingRequest::Signature(file, revision, at) => {
            let help = ok.then(|| lsp::parse::<SignatureHelpRequest>(result));
            Answer::Signature((file, revision, at), help.flatten().flatten())
        }
        PendingRequest::Hierarchy(step) => Answer::Hierarchy(step, result),
        PendingRequest::Places(file, revision, method, from) => {
            let answer = match failure {
                Some(failure) => Err(failure),
                None => Ok(lsp::locations(places(method, result))),
            };
            Answer::Places((file, revision), (method, from), answer)
        }
    })
}

/// Ответ на `initialize`: сервер готов, его возможности и легенда токенов запомнены.
fn started(service: &mut Service, result: Value) {
    let hierarchy = offers_hierarchy(&result);
    let answer = lsp::parse::<Initialize>(result);
    let capabilities = answer.map(|answer| answer.capabilities).unwrap_or_default();
    service.ready = true;
    service.legend = legend(&capabilities);
    service.abilities = super::ServerCapabilities {
        hierarchy,
        ..super::ServerCapabilities::of(&capabilities)
    };
    (service.server).notify::<Initialized>(InitializedParams {}, None);
}
