//! Вопросы серверу языка: параметры по протоколу, о чём ответ и как он читается.

use std::sync::Arc;

use lsp_types::{
    CompletionContext, CompletionParams, CompletionTriggerKind, DocumentSymbolParams,
    GotoDefinitionParams, HoverParams, InlayHintParams, PartialResultParams, Position, Range,
    ReferenceContext, ReferenceParams, SemanticTokensParams, SemanticTokensResult,
    SignatureHelpParams, TextDocumentIdentifier, TextDocumentPositionParams,
    TypeHierarchyPrepareParams, TypeHierarchySubtypesParams, TypeHierarchySupertypesParams,
    WorkDoneProgressParams,
    request::{
        CodeActionRequest, CodeActionResolveRequest, Completion, DocumentSymbolRequest,
        GotoDefinition, GotoImplementation, HoverRequest, InlayHintRequest, References, Request,
        SemanticTokensFullRequest, SignatureHelpRequest, TypeHierarchyPrepare,
        TypeHierarchySubtypes, TypeHierarchySupertypes,
    },
};
use pepe_core::{Snapshot, TextPosition};
use pepe_lib::{
    lang::{semantic_tokens::decode, syntax::HighlightKind},
    lsp::{self, LocationKind, SignatureTrigger, problems::fixes, server_features::ServerFeatures},
};
use serde_json::Value;

use super::msg::{HierarchyRequest, NoAnswerReason, QuestionKind};
use crate::{
    exec::{
        view::WorkIndicator,
        work::{DependsOn, Query, Subscription},
    },
    system::{Inlays, ServerAnswer, ServerReply},
};

impl QuestionKind {
    /// Ответит только сервер, который прочёл проект: полсписка и "ничего нет" хуже отказа.
    pub(super) fn needs_indexed_project(&self) -> bool {
        matches!(
            self,
            QuestionKind::Locations(..)
                | QuestionKind::Target(_)
                | QuestionKind::Hover(_)
                | QuestionKind::TypeHierarchy(_)
        )
    }

    /// Почему сервер с возможностями `it` на такое не ответит.
    pub(super) fn refusal(&self, it: &ServerFeatures) -> Option<NoAnswerReason> {
        let unable = match self {
            QuestionKind::Fixes(..) | QuestionKind::Resolve(_) => !it.actions,
            QuestionKind::Inlays(_) => !it.inlays,
            QuestionKind::TypeHierarchy(_) => !it.hierarchy,
            QuestionKind::Signature(call, _) => match (&it.signature, call) {
                (Some(signs), SignatureTrigger::Typed(sign)) if !signs.contains(sign) => {
                    return Some(NoAnswerReason::NotTrigger);
                }
                (signs, _) => signs.is_none(),
            },
            QuestionKind::Locations(..)
            | QuestionKind::Target(_)
            | QuestionKind::Hover(_)
            | QuestionKind::Complete(_) => false,
        };

        unable.then_some(NoAnswerReason::Unable)
    }
}

/// Вопрос `R` серверу подписки `sub`; `about` - от чего зависит ответ, `None` - он не помнится.
fn request<R: Request>(
    sub: &Subscription,
    params: &R::Params,
    about: Option<DependsOn>,
    read: impl FnOnce(Value) -> ServerAnswer + Send + 'static,
) -> Query<ServerReply> {
    let server = sub.id();
    let params = serde_json::to_value(params).expect("типы протокола записываются в JSON");
    let question = format!("{} {params}", R::METHOD);
    let query = Query::to_process(sub, move |system, answer| {
        let answer = answer.map(|said: Result<Value, String>| {
            ServerReply(said.map(|result| Arc::new(read(result))))
        });
        system.ask_server(server, R::METHOD, params, answer);
    });

    match about {
        Some(about) => query.cached_for(about, question),
        None => query,
    }
}

fn document(text: &Snapshot) -> TextDocumentIdentifier {
    TextDocumentIdentifier::new(lsp::uri(text.path()))
}

/// Место текста в единицах UTF-16.
fn position_params(text: &Snapshot, at: TextPosition) -> TextDocumentPositionParams {
    let line = match at.line < text.line_count() {
        true => text.line(at.line),
        false => String::new(),
    };
    let units: usize = line.chars().take(at.column).map(char::len_utf16).sum();

    TextDocumentPositionParams::new(document(text), Position::new(at.line as u32, units as u32))
}

fn work() -> WorkDoneProgressParams {
    WorkDoneProgressParams::default()
}

fn partial() -> PartialResultParams {
    PartialResultParams::default()
}

/// Структура файла `file`.
pub(super) fn symbols(sub: &Subscription, file: &std::path::Path) -> Query<ServerReply> {
    let params = DocumentSymbolParams {
        text_document: TextDocumentIdentifier::new(lsp::uri(file)),
        work_done_progress_params: work(),
        partial_result_params: partial(),
    };
    let about = Some(DependsOn::File(file.to_owned()));

    request::<DocumentSymbolRequest>(sub, &params, about, |result| {
        let symbols = lsp::parse::<DocumentSymbolRequest>(result).flatten();

        ServerAnswer::Symbols(symbols.map(Arc::new))
    })
}

/// Токены текста `text`; `legend` - цвета их видов.
pub(super) fn tokens(
    sub: &Subscription,
    text: &Snapshot,
    legend: Arc<[Option<HighlightKind>]>,
) -> Query<ServerReply> {
    let params = SemanticTokensParams {
        work_done_progress_params: work(),
        partial_result_params: partial(),
        text_document: document(text),
    };
    let about = Some(DependsOn::File(text.path().to_owned()));

    request::<SemanticTokensFullRequest>(sub, &params, about, move |result| {
        let data = match lsp::parse::<SemanticTokensFullRequest>(result).flatten() {
            Some(SemanticTokensResult::Tokens(tokens)) => tokens.data,
            Some(SemanticTokensResult::Partial(part)) => part.data,
            None => Vec::new(),
        };

        ServerAnswer::Tokens(decode(&data, &legend).into())
    })
}

fn query_locations(
    sub: &Subscription,
    (method, at): (LocationKind, TextDocumentPositionParams),
) -> Query<ServerReply> {
    let about = Some(DependsOn::Project);
    let read =
        move |result| ServerAnswer::Locations(lsp::locations(lsp::parse_locations(method, result)));
    let goto = |at| GotoDefinitionParams {
        text_document_position_params: at,
        work_done_progress_params: work(),
        partial_result_params: partial(),
    };

    match method {
        LocationKind::Definition => request::<GotoDefinition>(sub, &goto(at), about, read),
        LocationKind::Implementation => request::<GotoImplementation>(sub, &goto(at), about, read),
        LocationKind::References => {
            let params = ReferenceParams {
                text_document_position: at,
                work_done_progress_params: work(),
                partial_result_params: partial(),
                // Само определение в использования не входит.
                context: ReferenceContext {
                    include_declaration: false,
                },
            };

            request::<References>(sub, &params, about, read)
        }
    }
}

fn types(sub: &Subscription, step: HierarchyRequest) -> Query<ServerReply> {
    let about = Some(DependsOn::Project);
    match step {
        HierarchyRequest::Outline(file) => symbols(sub, &file),
        HierarchyRequest::Prepare(file, at) => {
            let params = TypeHierarchyPrepareParams {
                text_document_position_params: TextDocumentPositionParams::new(
                    TextDocumentIdentifier::new(lsp::uri(&file)),
                    Position::new(at.line as u32, at.column as u32),
                ),
                work_done_progress_params: work(),
            };

            request::<TypeHierarchyPrepare>(sub, &params, about, |result| {
                let items = lsp::parse::<TypeHierarchyPrepare>(result).flatten();

                ServerAnswer::TypeHierarchy(items.unwrap_or_default())
            })
        }
        HierarchyRequest::Supertypes(item) => {
            let params = TypeHierarchySupertypesParams {
                item: *item,
                work_done_progress_params: work(),
                partial_result_params: partial(),
            };

            request::<TypeHierarchySupertypes>(sub, &params, about, |result| {
                let items = lsp::parse::<TypeHierarchySupertypes>(result).flatten();

                ServerAnswer::TypeHierarchy(items.unwrap_or_default())
            })
        }
        HierarchyRequest::Subtypes(item) => {
            let params = TypeHierarchySubtypesParams {
                item: *item,
                work_done_progress_params: work(),
                partial_result_params: partial(),
            };

            request::<TypeHierarchySubtypes>(sub, &params, about, |result| {
                let items = lsp::parse::<TypeHierarchySubtypes>(result).flatten();

                ServerAnswer::TypeHierarchy(items.unwrap_or_default())
            })
        }
    }
}

/// Вопрос `kind` о тексте `text`. Набор и исправления спрашивают при правке текста: их ответы не
/// помнятся.
pub(super) fn query(sub: &Subscription, text: &Snapshot, kind: QuestionKind) -> Query<ServerReply> {
    match kind {
        QuestionKind::Locations(method, at) => {
            query_locations(sub, (method, position_params(text, at)))
                .indicator(WorkIndicator::QueryingServer)
        }
        QuestionKind::Target(at) => {
            query_locations(sub, (LocationKind::Definition, position_params(text, at)))
        }
        QuestionKind::Hover(at) => {
            let params = HoverParams {
                text_document_position_params: position_params(text, at),
                work_done_progress_params: work(),
            };

            request::<HoverRequest>(sub, &params, Some(DependsOn::Project), |result| {
                ServerAnswer::Hover(lsp::parse::<HoverRequest>(result).flatten())
            })
        }
        QuestionKind::Complete(at) => {
            let params = CompletionParams {
                text_document_position: position_params(text, at),
                work_done_progress_params: work(),
                partial_result_params: partial(),
                context: Some(CompletionContext {
                    trigger_kind: CompletionTriggerKind::INVOKED,
                    trigger_character: None,
                }),
            };

            request::<Completion>(sub, &params, None, |result| {
                ServerAnswer::Completions(lsp::parse::<Completion>(result).flatten())
            })
        }
        QuestionKind::Signature(call, at) => {
            let params = SignatureHelpParams {
                context: Some(call.context()),
                text_document_position_params: position_params(text, at),
                work_done_progress_params: work(),
            };

            request::<SignatureHelpRequest>(sub, &params, None, |result| {
                ServerAnswer::Signature(lsp::parse::<SignatureHelpRequest>(result).flatten())
            })
        }
        QuestionKind::Fixes(problems, at) => {
            let params = fixes(position_params(text, at), &problems);

            request::<CodeActionRequest>(sub, &params, None, |result| {
                let actions = lsp::parse::<CodeActionRequest>(result).flatten();

                ServerAnswer::Fixes(actions.unwrap_or_default())
            })
        }
        QuestionKind::Resolve(action) => {
            request::<CodeActionResolveRequest>(sub, &action, None, |result| {
                let action = lsp::parse::<CodeActionResolveRequest>(result);

                ServerAnswer::ResolvedFix(action.map(Box::new))
            })
        }
        QuestionKind::Inlays(lines) => {
            let edge = |line: usize| Position::new(line as u32, 0);
            let params = InlayHintParams {
                work_done_progress_params: work(),
                text_document: document(text),
                range: Range::new(edge(lines.start), edge(lines.end)),
            };
            let about = Some(DependsOn::File(text.path().to_owned()));

            request::<InlayHintRequest>(sub, &params, about, |result| {
                let hints = lsp::parse::<InlayHintRequest>(result).flatten();

                ServerAnswer::Inlays(Inlays(hints.unwrap_or_default()))
            })
        }
        QuestionKind::TypeHierarchy(step) => types(sub, step),
    }
}
