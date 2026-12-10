//! Вопросы языковому серверу: о месте в тексте (`send`), семантические токены и структура
//! файла; вопрос, заданный до конца первого скана, ждёт его.

use std::path::Path;

use lsp_types::{
    CompletionContext, CompletionParams, CompletionTriggerKind, DocumentSymbolParams,
    GotoDefinitionParams, HoverParams, PartialResultParams, Position, ReferenceContext,
    ReferenceParams, SemanticTokensParams, SignatureHelpParams, TextDocumentIdentifier,
    TextDocumentPositionParams, WorkDoneProgressParams,
    request::{
        CodeActionRequest, Completion, DocumentSymbolRequest, GotoDefinition, GotoImplementation,
        HoverRequest, References, SemanticTokensFullRequest, SignatureHelpRequest,
    },
};

use super::{Kind, PendingRequest, Places, Question, Service, send_text};
use crate::lsp;

/// Отправляет готовому серверу отложенный вопрос, когда он закончил первый скан проекта.
pub(crate) fn ask(service: &mut Service) {
    if service.scanning() {
        return;
    }
    if let Some(question) = service.wanted.take() {
        send(service, question, None);
    }
}

/// Спрашивает семантические токены текста `revision` файла `file`; прежний вопрос о них
/// отменяется и у сервера: ответ устарел бы.
pub(super) fn ask_tokens(service: &mut Service, file: &Path, revision: u64) {
    if service.legend.is_empty() {
        return;
    }
    service.cancel(|asked| matches!(asked, PendingRequest::Tokens(known, _) if known == file));
    let params = SemanticTokensParams {
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
        text_document: TextDocumentIdentifier::new(lsp::uri(file)),
    };
    let id = (service.server).request::<SemanticTokensFullRequest>(params);
    service
        .asked
        .insert(id, PendingRequest::Tokens(file.to_owned(), revision));
}

/// Спрашивает структуру текста `revision` файла `file` (хлебные крошки); прежний вопрос о ней
/// отменяется и у сервера.
pub(super) fn ask_symbols(service: &mut Service, file: &Path, revision: u64) {
    if !service.abilities.symbols {
        return;
    }
    service.cancel(|asked| matches!(asked, PendingRequest::Symbols(known, _) if known == file));
    let params = DocumentSymbolParams {
        text_document: TextDocumentIdentifier::new(lsp::uri(file)),
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    };
    let id = (service.server).request::<DocumentSymbolRequest>(params);
    service
        .asked
        .insert(id, PendingRequest::Symbols(file.to_owned(), revision));
}

/// Отправляет серверу вопрос: сначала текст файла, если сервер его не знает или знает другой;
/// `buffer` - буфер файла, правки которого уходят диапазоном.
pub(crate) fn send(service: &mut Service, question: Question, buffer: Option<&pepe_core::Buffer>) {
    let revision = question.revision;
    let known = service.opened.get(&question.file).map(|(known, _)| *known);
    if known != Some(revision)
        && let Some(text) = question.text
    {
        send_text(
            service,
            question.file.clone(),
            question.language,
            text,
            buffer,
        );
    }
    let (line, character) = question.position;
    let at = TextDocumentPositionParams::new(
        TextDocumentIdentifier::new(lsp::uri(&question.file)),
        Position::new(line as u32, character as u32),
    );
    let (work, partial) = (
        WorkDoneProgressParams::default(),
        PartialResultParams::default(),
    );
    let places = GotoDefinitionParams {
        text_document_position_params: at.clone(),
        work_done_progress_params: work.clone(),
        partial_result_params: partial.clone(),
    };
    let (server, file) = (&mut service.server, question.file);
    // `context` - только у использований (само определение в их список не входит),
    // дополнения (вызвано набором) и параметров вызова.
    let (id, asked) = match question.kind {
        Kind::Places(method, spot, from) => {
            let id = match method {
                Places::Definition => server.request::<GotoDefinition>(places),
                Places::Implementation => server.request::<GotoImplementation>(places),
                Places::References => {
                    let params = ReferenceParams {
                        text_document_position: at,
                        work_done_progress_params: work,
                        partial_result_params: partial,
                        context: ReferenceContext {
                            include_declaration: false,
                        },
                    };
                    server.request::<References>(params)
                }
            };

            (
                id,
                PendingRequest::Places(file, revision, method, spot, from),
            )
        }
        Kind::Target(word) => {
            let id = server.request::<GotoDefinition>(places);

            (id, PendingRequest::Target(file, revision, word))
        }
        Kind::Parent(interface) => {
            let id = server.request::<GotoDefinition>(places);

            (id, PendingRequest::Parent(file, interface))
        }
        Kind::Heirs(class) => {
            let id = server.request::<GotoImplementation>(places);

            (id, PendingRequest::Heirs(file, class))
        }
        Kind::Complete => {
            let params = CompletionParams {
                text_document_position: at,
                work_done_progress_params: work,
                partial_result_params: partial,
                context: Some(CompletionContext {
                    trigger_kind: CompletionTriggerKind::INVOKED,
                    trigger_character: None,
                }),
            };

            (
                server.request::<Completion>(params),
                PendingRequest::Complete(file, revision),
            )
        }
        Kind::Info(word) => {
            let params = HoverParams {
                text_document_position_params: at,
                work_done_progress_params: work,
            };

            (
                server.request::<HoverRequest>(params),
                PendingRequest::Info(file, revision, word),
            )
        }
        Kind::Signature(call) => {
            let params = SignatureHelpParams {
                context: Some(call.context()),
                text_document_position_params: at,
                work_done_progress_params: work,
            };
            let id = server.request::<SignatureHelpRequest>(params);

            (id, PendingRequest::Signature(file, revision, question.at))
        }
        Kind::Imports(problems) => {
            let params = crate::lang::imports::params(at, problems);
            let id = server.request::<CodeActionRequest>(params);

            (id, PendingRequest::Imports(file, revision, question.at))
        }
    };
    service.asked.insert(id, asked);
}
