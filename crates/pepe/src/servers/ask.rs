//! Составляет запросы серверу языка: параметры протокола, от чего зависит ответ и как его
//! прочитать.

use std::{ops, path::Path, sync::Arc};

use lsp_types::{
    CompletionContext, CompletionParams, CompletionTriggerKind, DocumentFormattingParams,
    DocumentRangeFormattingParams, DocumentSymbolParams, FormattingOptions, GotoDefinitionParams,
    HoverParams, InlayHintParams, PartialResultParams, Position, Range, ReferenceContext,
    ReferenceParams, RenameParams, SemanticTokensParams, SemanticTokensResult, SignatureHelpParams,
    TextDocumentIdentifier, TextDocumentPositionParams, TextEdit, TypeHierarchyPrepareParams,
    TypeHierarchySubtypesParams, TypeHierarchySupertypesParams, WorkDoneProgressParams,
    request::{
        CodeActionRequest, CodeActionResolveRequest, Completion, DocumentSymbolRequest, Formatting,
        GotoDefinition, GotoImplementation, HoverRequest, InlayHintRequest, PrepareRenameRequest,
        RangeFormatting, References, Rename, Request, SemanticTokensFullRequest,
        SignatureHelpRequest, TypeHierarchyPrepare, TypeHierarchySubtypes, TypeHierarchySupertypes,
        WorkspaceSymbolRequest,
    },
};
use pepe_core::{IndentStyle, Indentation, Snapshot, TextPosition};
use pepe_lib::{
    hints::breadcrumbs,
    infra::failure::Failure,
    lang::{completion, semantic_tokens::decode, syntax::HighlightKind},
    lsp::{
        self, LocationKind, SignatureTrigger,
        problems::fixes,
        rename::{file_edits, rename_target},
        server_features::ServerFeatures,
    },
    nav::{hierarchy::Type, symbols::symbol_matches},
};
use pepe_ui::text::UiText;
use serde_json::{Value, json};

use super::msg::{HierarchyRequest, NoAnswerReason, QuestionKind};
use crate::{
    exec::{
        view::WorkRank,
        work::{DependsOn, Query, Subscription},
    },
    system::{FileStructure, Inlays, ServerAnswer, ServerReply},
};

impl QuestionKind {
    /// Нужен ли сервер, который прочёл проект: неполный список и "ничего нет" хуже отказа.
    pub(super) fn needs_indexed_project(&self) -> bool {
        matches!(
            self,
            QuestionKind::Locations(..)
                | QuestionKind::Target(_)
                | QuestionKind::Hover(_)
                | QuestionKind::Symbols(_)
                | QuestionKind::PrepareRename(_)
                | QuestionKind::Rename { .. }
                | QuestionKind::TypeHierarchy(_)
        )
    }

    /// Просьба пользователя: она запускает отложенный сервер, ждёт, пока он готовится, а об
    /// отсутствии сервера сообщает.
    pub(super) fn starts_server(&self) -> bool {
        matches!(
            self,
            QuestionKind::Locations(..)
                | QuestionKind::PrepareRename(_)
                | QuestionKind::Rename { .. }
                | QuestionKind::Format { .. }
        )
    }

    /// Почему сервер с возможностями `features` на этот вопрос не ответит.
    pub(super) fn refusal(&self, features: &ServerFeatures) -> Option<NoAnswerReason> {
        let is_unsupported = match self {
            QuestionKind::Fixes(..) | QuestionKind::Resolve(_) => !features.actions,
            QuestionKind::Inlays(_) => !features.inlays,
            QuestionKind::PrepareRename(_) | QuestionKind::Rename { .. } => !features.rename,
            QuestionKind::Format { .. } => !features.formats,
            QuestionKind::TypeHierarchy(_) => !features.hierarchy,
            QuestionKind::Signature(trigger, _) => match (&features.signature, trigger) {
                (Some(trigger_characters), SignatureTrigger::Typed(character))
                    if !trigger_characters.contains(character) =>
                {
                    return Some(NoAnswerReason::NotTrigger);
                }
                (trigger_characters, _) => trigger_characters.is_none(),
            },
            QuestionKind::Locations(LocationKind::Definition, _) | QuestionKind::Target(_) => {
                !features.definition
            }
            QuestionKind::Locations(LocationKind::References, _) => !features.references,
            QuestionKind::Locations(LocationKind::Implementation, _) => !features.implementation,
            QuestionKind::Hover(_) => !features.hover,
            QuestionKind::Symbols(_) => !features.project_symbols,
            QuestionKind::Complete(_) => !features.completion,
        };

        is_unsupported.then_some(NoAnswerReason::Unable)
    }
}

/// Запрос `R` серверу подписки `subscription`. Ответ хранится, пока не изменится `dependency`; при
/// `None` он не хранится.
fn request<R: Request>(
    subscription: &Subscription,
    params: &R::Params,
    dependency: Option<DependsOn>,
    parse_answer: impl FnOnce(Value) -> ServerAnswer + Send + 'static,
) -> Query<ServerReply> {
    let json_params = serde_json::to_value(params).expect("типы протокола записываются в JSON");

    request_with::<R>(subscription, json_params, dependency, parse_answer)
}

/// То же, что `request`, с готовыми параметрами: в них могут быть поля расширений протокола.
fn request_with<R: Request>(
    subscription: &Subscription,
    json_params: Value,
    dependency: Option<DependsOn>,
    parse_answer: impl FnOnce(Value) -> ServerAnswer + Send + 'static,
) -> Query<ServerReply> {
    let cache_key = format!("{} {json_params}", R::METHOD);
    let query = uncached_request::<R>(subscription, json_params, parse_answer);

    match dependency {
        Some(dependency) => query.cached_for(dependency, cache_key),
        None => query,
    }
}

/// Запрос `R`, ответ на который не хранится.
fn uncached_request<R: Request>(
    subscription: &Subscription,
    json_params: Value,
    parse_answer: impl FnOnce(Value) -> ServerAnswer + Send + 'static,
) -> Query<ServerReply> {
    let server = subscription.id();

    Query::to_process(subscription, move |system, reply_sender| {
        let reply_sender = reply_sender.map(|reply: Result<Value, Failure>| {
            ServerReply(reply.map(|result| Arc::new(parse_answer(result))))
        });
        system.ask_server(server, R::METHOD, json_params, reply_sender);
    })
}

fn document(text: &Snapshot) -> TextDocumentIdentifier {
    TextDocumentIdentifier::new(lsp::uri(text.path()))
}

/// Конец текста.
fn last_position(text: &Snapshot) -> Position {
    let line = text.line_count().saturating_sub(1);

    Position::new(line as u32, text.line(line).encode_utf16().count() as u32)
}

/// Место `position` с позицией в строке в единицах UTF-16.
fn position_params(text: &Snapshot, position: TextPosition) -> TextDocumentPositionParams {
    let line = match position.line < text.line_count() {
        true => text.line(position.line),
        false => String::new(),
    };
    let utf16_column: usize = line
        .chars()
        .take(position.column)
        .map(char::len_utf16)
        .sum();

    TextDocumentPositionParams::new(
        document(text),
        Position::new(position.line as u32, utf16_column as u32),
    )
}

/// Метка хода (`workDoneToken`) не передаётся: ход вопроса пользователя показывает его значок
/// (`Query::indicator`), а фоновый вопрос хода не показывает вовсе.
fn work_done_params() -> WorkDoneProgressParams {
    WorkDoneProgressParams::default()
}

fn partial_result_params() -> PartialResultParams {
    PartialResultParams::default()
}

fn symbols_params(file: &Path) -> DocumentSymbolParams {
    DocumentSymbolParams {
        text_document: TextDocumentIdentifier::new(lsp::uri(file)),
        work_done_progress_params: work_done_params(),
        partial_result_params: partial_result_params(),
    }
}

/// Запрос структуры открытого текста `text`. Ответ разбирается в фоне: в большом файле десятки
/// тысяч частей.
pub(super) fn outline(subscription: &Subscription, text: &Snapshot) -> Query<ServerReply> {
    let params = serde_json::to_value(symbols_params(text.path()));
    let params = params.expect("типы протокола записываются в JSON");
    let dependency = DependsOn::File(text.path().to_owned());
    let cache_key = format!(
        "{} {}",
        DocumentSymbolRequest::METHOD,
        text.path().display()
    );
    let text = text.clone();
    let parse_answer = move |result| {
        let response = lsp::parse::<DocumentSymbolRequest>(result).flatten();

        ServerAnswer::Outline(response.map(|response| FileStructure {
            types: Arc::new(Type::all(Some(&response))),
            symbols: Arc::new(breadcrumbs::symbols(Some(&response), &text)),
        }))
    };

    uncached_request::<DocumentSymbolRequest>(subscription, params, parse_answer)
        .cached_for(dependency, cache_key)
}

/// Запрос структуры файла `file`.
fn symbols(subscription: &Subscription, file: &Path) -> Query<ServerReply> {
    let params = symbols_params(file);
    let dependency = Some(DependsOn::File(file.to_owned()));

    request::<DocumentSymbolRequest>(subscription, &params, dependency, |result| {
        let symbols = lsp::parse::<DocumentSymbolRequest>(result).flatten();

        ServerAnswer::Symbols(symbols.map(Arc::new))
    })
}

/// Запрос символов проекта, подходящих под набранное `typed_text`.
pub(super) fn project_symbols(
    subscription: &Subscription,
    typed_text: String,
) -> Query<ServerReply> {
    // `searchKind` - расширение rust-analyzer: без него он ищет только типы. Остальные серверы
    // незнакомое поле пропускают.
    let params = json!({"query": typed_text, "searchKind": "allSymbols"});
    let dependency = Some(DependsOn::Project);

    request_with::<WorkspaceSymbolRequest>(subscription, params, dependency, move |result| {
        let response = lsp::parse::<WorkspaceSymbolRequest>(result).flatten();

        ServerAnswer::ProjectSymbols(symbol_matches(response, &typed_text))
    })
}

/// Запрос токенов текста `text`; `legend` - цвета типов токенов.
pub(super) fn tokens(
    subscription: &Subscription,
    text: &Snapshot,
    legend: Arc<[Option<HighlightKind>]>,
) -> Query<ServerReply> {
    let params = SemanticTokensParams {
        work_done_progress_params: work_done_params(),
        partial_result_params: partial_result_params(),
        text_document: document(text),
    };
    let dependency = Some(DependsOn::File(text.path().to_owned()));

    request::<SemanticTokensFullRequest>(subscription, &params, dependency, move |result| {
        let data = match lsp::parse::<SemanticTokensFullRequest>(result).flatten() {
            Some(SemanticTokensResult::Tokens(tokens)) => tokens.data,
            Some(SemanticTokensResult::Partial(partial_result)) => partial_result.data,
            None => Vec::new(),
        };

        ServerAnswer::Tokens(Arc::new(decode(&data, &legend)))
    })
}

fn query_locations(
    subscription: &Subscription,
    (kind, position): (LocationKind, TextDocumentPositionParams),
) -> Query<ServerReply> {
    let dependency = Some(DependsOn::Project);
    let parse_answer =
        move |result| ServerAnswer::Locations(lsp::locations(lsp::parse_locations(kind, result)));
    let goto_params = |position| GotoDefinitionParams {
        text_document_position_params: position,
        work_done_progress_params: work_done_params(),
        partial_result_params: partial_result_params(),
    };

    match kind {
        LocationKind::Definition => request::<GotoDefinition>(
            subscription,
            &goto_params(position),
            dependency,
            parse_answer,
        ),
        LocationKind::Implementation => request::<GotoImplementation>(
            subscription,
            &goto_params(position),
            dependency,
            parse_answer,
        ),
        LocationKind::References => {
            let params = ReferenceParams {
                text_document_position: position,
                work_done_progress_params: work_done_params(),
                partial_result_params: partial_result_params(),
                // Само определение в использования не входит.
                context: ReferenceContext {
                    include_declaration: false,
                },
            };

            request::<References>(subscription, &params, dependency, parse_answer)
        }
    }
}

fn hierarchy_query(
    subscription: &Subscription,
    hierarchy_request: HierarchyRequest,
) -> Query<ServerReply> {
    let dependency = Some(DependsOn::Project);
    match hierarchy_request {
        HierarchyRequest::Outline(file) => symbols(subscription, &file),
        HierarchyRequest::Prepare(file, position) => {
            let params = TypeHierarchyPrepareParams {
                text_document_position_params: TextDocumentPositionParams::new(
                    TextDocumentIdentifier::new(lsp::uri(&file)),
                    Position::new(position.line as u32, position.column as u32),
                ),
                work_done_progress_params: work_done_params(),
            };

            request::<TypeHierarchyPrepare>(subscription, &params, dependency, |result| {
                let items = lsp::parse::<TypeHierarchyPrepare>(result).flatten();

                ServerAnswer::TypeHierarchy(items.unwrap_or_default())
            })
        }
        HierarchyRequest::Supertypes(item) => {
            let params = TypeHierarchySupertypesParams {
                item: *item,
                work_done_progress_params: work_done_params(),
                partial_result_params: partial_result_params(),
            };

            request::<TypeHierarchySupertypes>(subscription, &params, dependency, |result| {
                let items = lsp::parse::<TypeHierarchySupertypes>(result).flatten();

                ServerAnswer::TypeHierarchy(items.unwrap_or_default())
            })
        }
        HierarchyRequest::Subtypes(item) => {
            let params = TypeHierarchySubtypesParams {
                item: *item,
                work_done_progress_params: work_done_params(),
                partial_result_params: partial_result_params(),
            };

            request::<TypeHierarchySubtypes>(subscription, &params, dependency, |result| {
                let items = lsp::parse::<TypeHierarchySubtypes>(result).flatten();

                ServerAnswer::TypeHierarchy(items.unwrap_or_default())
            })
        }
    }
}

/// Запрос правок, которые форматируют текст или его строки `lines`.
fn format_query(
    subscription: &Subscription,
    text: &Snapshot,
    lines: Option<ops::Range<usize>>,
    indentation: Indentation,
) -> Query<ServerReply> {
    let options = FormattingOptions {
        tab_size: match indentation.style {
            IndentStyle::Tabs => indentation.tab_width as u32,
            IndentStyle::Spaces => indentation.size as u32,
        },
        insert_spaces: indentation.style == IndentStyle::Spaces,
        ..FormattingOptions::default()
    };
    let parse_answer = |edits: Option<Vec<TextEdit>>| {
        let edits = edits.unwrap_or_default().into_iter().map(|edit| {
            (
                lsp::utf16_position(edit.range.start),
                lsp::utf16_position(edit.range.end),
                edit.new_text,
            )
        });

        ServerAnswer::Formatted(edits.collect())
    };
    let query = match lines {
        Some(lines) => {
            let last = lines.end.saturating_sub(1).max(lines.start);
            let last_column = text.line(last).encode_utf16().count();
            let params = DocumentRangeFormattingParams {
                text_document: document(text),
                range: Range {
                    start: Position::new(lines.start as u32, 0),
                    end: Position::new(last as u32, last_column as u32),
                },
                options,
                work_done_progress_params: work_done_params(),
            };

            request::<RangeFormatting>(subscription, &params, None, move |result| {
                parse_answer(lsp::parse::<RangeFormatting>(result).flatten())
            })
        }
        None => {
            let params = DocumentFormattingParams {
                text_document: document(text),
                options,
                work_done_progress_params: work_done_params(),
            };

            request::<Formatting>(subscription, &params, None, move |result| {
                parse_answer(lsp::parse::<Formatting>(result).flatten())
            })
        }
    };

    query.shown(UiText::WorkFormatting, WorkRank::Requested)
}

/// Запрос о тексте `text` по вопросу `kind`. Дополнение, параметры вызова и исправления
/// запрашивают при правке текста, поэтому их ответы не хранятся.
pub(super) fn query(
    subscription: &Subscription,
    text: &Snapshot,
    kind: QuestionKind,
) -> Query<ServerReply> {
    match kind {
        QuestionKind::Locations(location_kind, position) => query_locations(
            subscription,
            (location_kind, position_params(text, position)),
        )
        .shown(UiText::WorkDefining, WorkRank::Requested),
        QuestionKind::Target(position) => query_locations(
            subscription,
            (LocationKind::Definition, position_params(text, position)),
        ),
        QuestionKind::Hover(position) => {
            let params = HoverParams {
                text_document_position_params: position_params(text, position),
                work_done_progress_params: work_done_params(),
            };

            request::<HoverRequest>(subscription, &params, Some(DependsOn::Project), |result| {
                ServerAnswer::Hover(lsp::parse::<HoverRequest>(result).flatten())
            })
        }
        QuestionKind::Symbols(name) => project_symbols(subscription, name),
        QuestionKind::Complete(position) => {
            let params = CompletionParams {
                text_document_position: position_params(text, position),
                work_done_progress_params: work_done_params(),
                partial_result_params: partial_result_params(),
                context: Some(CompletionContext {
                    trigger_kind: CompletionTriggerKind::INVOKED,
                    trigger_character: None,
                }),
            };

            request::<Completion>(subscription, &params, None, |result| {
                let response = lsp::parse::<Completion>(result).flatten();

                ServerAnswer::Completions(completion::server::items(response))
            })
        }
        QuestionKind::Signature(trigger, position) => {
            let params = SignatureHelpParams {
                context: Some(trigger.context()),
                text_document_position_params: position_params(text, position),
                work_done_progress_params: work_done_params(),
            };

            request::<SignatureHelpRequest>(subscription, &params, None, |result| {
                ServerAnswer::Signature(lsp::parse::<SignatureHelpRequest>(result).flatten())
            })
        }
        QuestionKind::Fixes(problems, position) => {
            let params = fixes(position_params(text, position), &problems);

            request::<CodeActionRequest>(subscription, &params, None, |result| {
                let actions = lsp::parse::<CodeActionRequest>(result).flatten();

                ServerAnswer::Fixes(actions.unwrap_or_default())
            })
        }
        QuestionKind::PrepareRename(position) => {
            let params = position_params(text, position);

            request::<PrepareRenameRequest>(subscription, &params, None, |result| {
                let response = lsp::parse::<PrepareRenameRequest>(result).flatten();

                ServerAnswer::RenameTarget(rename_target(response))
            })
            .shown(UiText::WorkDefining, WorkRank::Requested)
        }
        QuestionKind::Rename { at, new_name } => {
            let params = RenameParams {
                text_document_position: position_params(text, at),
                new_name,
                work_done_progress_params: work_done_params(),
            };

            request::<Rename>(subscription, &params, None, |result| {
                let edit = lsp::parse::<Rename>(result).flatten();

                ServerAnswer::Renamed(file_edits(&edit.unwrap_or_default()))
            })
            .shown(UiText::WorkDefining, WorkRank::Requested)
        }
        QuestionKind::Format { lines, indentation } => {
            format_query(subscription, text, lines, indentation)
        }
        QuestionKind::Resolve(action) => {
            request::<CodeActionResolveRequest>(subscription, &action, None, |result| {
                let action = lsp::parse::<CodeActionResolveRequest>(result);

                ServerAnswer::ResolvedFix(action.map(Box::new))
            })
        }
        QuestionKind::Inlays(lines) => {
            // Строки за последней нет, и место в ней сервер считает ошибкой.
            let line_start = |line: usize| match line < text.line_count() {
                true => Position::new(line as u32, 0),
                false => last_position(text),
            };
            let params = InlayHintParams {
                work_done_progress_params: work_done_params(),
                text_document: document(text),
                range: Range::new(line_start(lines.start), line_start(lines.end)),
            };
            let dependency = Some(DependsOn::File(text.path().to_owned()));

            request::<InlayHintRequest>(subscription, &params, dependency, |result| {
                let hints = lsp::parse::<InlayHintRequest>(result).flatten();

                ServerAnswer::Inlays(Inlays(hints.unwrap_or_default()))
            })
        }
        QuestionKind::TypeHierarchy(hierarchy_request) => {
            hierarchy_query(subscription, hierarchy_request)
        }
    }
}
