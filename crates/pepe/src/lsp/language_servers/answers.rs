//! Разбор того, что присылает языковой сервер: ответы на вопросы, ход индексации, замечания,
//! легенда токенов.

use lsp_types::{
    GotoDefinitionResponse, InitializedParams, PublishDiagnosticsParams, SemanticTokensFullOptions,
    SemanticTokensResult, SemanticTokensServerCapabilities,
    notification::{Initialized, Notification, PublishDiagnostics},
    request::{
        CodeActionRequest, CodeActionResolveRequest, Completion, DocumentSymbolRequest,
        GotoDefinition, HoverRequest, Initialize, InlayHintRequest, References,
        SemanticTokensFullRequest, SignatureHelpRequest,
    },
};
use serde_json::Value;

use super::{PendingRequest, Places, ProgressUpdate, ask};
use crate::app::App;
use crate::lsp;
use crate::text::{Phrase, Text, t};

impl App {
    /// Ответ языкового сервера с номером запуска `id` на запрос редактора.
    pub(crate) fn server_replied(&mut self, id: u64, mut message: Value) {
        let found = self
            .lsp
            .services
            .iter_mut()
            .find(|(_, service)| service.server.id == id);
        let Some((command, service)) = found else {
            return;
        };
        if message.get("method").and_then(Value::as_str) == Some(PublishDiagnostics::METHOD) {
            let params = message.get_mut("params").map(Value::take);
            return match serde_json::from_value::<PublishDiagnosticsParams>(
                params.unwrap_or_default(),
            ) {
                Ok(params) => self.diagnosed(id, params),
                Err(error) => log!("замечания не по протоколу: {error}"),
            };
        }
        if message.get("method").is_some() {
            let progress = lsp::progress(&message);
            let token = lsp::progress_token(&message);
            let scanning = service.scanning();
            let update = service
                .indexing
                .note(progress.as_ref().map(|(kind, _)| *kind));
            let kind = progress.as_ref().map(|(kind, _)| kind);
            service
                .indexing
                .note_share(kind, token, progress.and_then(|(_, done)| done));
            let done = service.indexing.share();
            match update {
                // Ход работы: меняется только доля в подписи, и кадр - только если она другая.
                ProgressUpdate::Report => {
                    let busy = service.indexing.busy();
                    let indexed = done.or(self.lsp.indexed).filter(|_| busy);
                    if std::mem::replace(&mut self.lsp.indexed, indexed) != indexed {
                        self.redraw();
                    }
                    return;
                }
                ProgressUpdate::Other => return,
                ProgressUpdate::Changed => {}
            }
            // Доля сделанного, если сервер её сообщает, идёт в подпись индексации.
            let busy = service.indexing.busy();
            self.lsp.indexed = done.or(self.lsp.indexed).filter(|_| busy);
            ask(service);
            // Знаки интерфейсов всех вкладок пересчитываются один раз - когда первый скан
            // закончился.
            let ready = scanning && !service.scanning();
            self.rest();
            if ready {
                self.resolve_tabs();
            }

            return;
        }
        let number = message.get("id").and_then(Value::as_u64);
        // Ответ из кэша оставляет вопрос ждать свежего ответа сервера; свежий, совпавший
        // с показанным из кэша, не показывается снова.
        let show = service.server.should_show(&message);
        let asked = match message.get(lsp::cached::MARK).is_some() {
            true => number.and_then(|number| service.asked.get(&number).cloned()),
            false => number.and_then(|number| service.asked.remove(&number)),
        };
        let Some(asked) = asked else {
            return;
        };
        if !show {
            return self.rest();
        }
        let failure = message.get("error").map(|error| {
            let reason = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or(t(Text::NoExplanation));

            Phrase::ServerSays(&reason).to_string()
        });
        let result = message
            .get_mut("result")
            .map(Value::take)
            .unwrap_or_default();
        match (asked, failure) {
            (PendingRequest::Start, None) => {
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
                ask(service);
                // Открытые файлы уходят серверу сразу: он присылает их ошибки.
                (0..self.tabs.len()).for_each(|index| self.sync_server(index));
            }
            (PendingRequest::Start, Some(failure)) => {
                // Сервер, который не начал работу, останавливается и ждёт Ctrl+B, как упавший
                // сразу после запуска.
                let command = command.clone();
                self.lsp.services.remove(&command);
                self.lsp.defer_start(&command);
                self.rest();
                let key = self.painter.key(pepe_ui::keys::Act::CodeDefinition);
                let failure = Phrase::ServerRestartsBy {
                    failure: &failure,
                    key: &key,
                };
                self.fail(failure.to_string());
            }
            (PendingRequest::Target(file, revision, word), failure) => {
                let places = lsp::locations(lsp::parse::<GotoDefinition>(result).flatten());
                self.answered_hover(
                    file,
                    revision,
                    word,
                    failure.is_none() && !places.is_empty(),
                );
            }
            (PendingRequest::Complete(file, revision), None) => {
                self.completed(file, revision, lsp::parse::<Completion>(result).flatten());
            }
            (PendingRequest::Complete(..), Some(failure)) => log!("дополнение: {failure}"),
            (PendingRequest::Info(file, revision, word), None) => {
                let hover = lsp::parse::<HoverRequest>(result).flatten();
                self.answered_info((file, revision, word), hover);
            }
            (PendingRequest::Info(..), Some(_)) => {}
            (PendingRequest::Tokens(file, revision), None) => {
                let data = match lsp::parse::<SemanticTokensFullRequest>(result).flatten() {
                    Some(SemanticTokensResult::Tokens(tokens)) => tokens.data,
                    Some(SemanticTokensResult::Partial(part)) => part.data,
                    None => Vec::new(),
                };
                let tokens = crate::lang::semantic_tokens::decode(&data, &service.legend);
                self.tokens_arrived(file, revision, tokens);
            }
            (PendingRequest::Tokens(..), Some(failure)) => {
                log!("семантическая подсветка: {failure}")
            }
            (PendingRequest::Symbols(file, revision), None) => {
                let symbols = lsp::parse::<DocumentSymbolRequest>(result).flatten();
                self.answered_symbols(file, revision, symbols);
            }
            (PendingRequest::Symbols(..), Some(failure)) => log!("структура файла: {failure}"),
            (PendingRequest::Fixes(file, revision, at), None) => {
                let actions = lsp::parse::<CodeActionRequest>(result).flatten();
                self.answered_fixes((file, revision, at), actions.unwrap_or_default());
            }
            (PendingRequest::Resolved(file, revision), None) => {
                let action = lsp::parse::<CodeActionResolveRequest>(result);
                self.resolved(file, revision, action);
            }
            (PendingRequest::Inlays(file, revision, lines), None) => {
                let hints = lsp::parse::<InlayHintRequest>(result).flatten();
                self.inlays_arrived((file, revision, lines), hints.unwrap_or_default());
            }
            (PendingRequest::Inlays(..), Some(failure)) => log!("подсказки в коде: {failure}"),
            (PendingRequest::Fixes(..) | PendingRequest::Resolved(..), Some(failure)) => {
                log!("быстрые исправления: {failure}");
            }
            (PendingRequest::Signature(file, revision, at), failure) => {
                let help = failure
                    .is_none()
                    .then(|| lsp::parse::<SignatureHelpRequest>(result));
                self.answered_signature((file, revision, at), help.flatten().flatten());
            }
            (PendingRequest::Hierarchy(step), _) => self.answered_hierarchy(step, result),
            (PendingRequest::Places(file, revision, method, at, from), failure) => {
                let answer = match failure {
                    Some(failure) => Err(failure),
                    None => Ok(lsp::locations(places(method, result))),
                };
                let question = number.unwrap_or_default();
                self.answered_places((file, revision, question), (method, at, from), answer);
            }
        }
    }
}

/// Ответ `result` на вопрос о местах `method`: использования - список мест, определение и
/// реализации - одно место, список мест или связей.
fn places(method: Places, result: Value) -> Option<GotoDefinitionResponse> {
    match method {
        Places::References => {
            (lsp::parse::<References>(result).flatten()).map(GotoDefinitionResponse::Array)
        }
        Places::Definition | Places::Implementation => {
            lsp::parse::<GotoDefinition>(result).flatten()
        }
    }
}

/// Объявил ли сервер в ответе `result` на `initialize` иерархию типов: `lsp-types` 0.97 этого
/// поля не знает.
fn offers_hierarchy(result: &Value) -> bool {
    match result.pointer("/capabilities/typeHierarchyProvider") {
        Some(Value::Bool(offered)) => *offered,
        Some(Value::Object(_)) => true,
        _ => false,
    }
}

/// Классы цвета видов семантических токенов сервера с возможностями `capabilities`; пусто -
/// сервер их не даёт или не умеет отдавать весь файл сразу.
pub(crate) fn legend(
    capabilities: &lsp_types::ServerCapabilities,
) -> Vec<Option<crate::lang::syntax::Class>> {
    let options = match &capabilities.semantic_tokens_provider {
        Some(SemanticTokensServerCapabilities::SemanticTokensOptions(options)) => options,
        Some(SemanticTokensServerCapabilities::SemanticTokensRegistrationOptions(registered)) => {
            &registered.semantic_tokens_options
        }
        None => return Vec::new(),
    };
    let full = matches!(
        options.full,
        Some(SemanticTokensFullOptions::Bool(true) | SemanticTokensFullOptions::Delta { .. })
    );
    if !full {
        return Vec::new();
    }

    (options.legend.token_types.iter())
        .map(|kind| crate::lang::semantic_tokens::class(kind.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::Indexing;
    use super::*;
    use serde_json::json;

    #[test]
    fn first_finished_work_ends_the_scan_later_works_only_keep_busy() {
        let mut indexing = Indexing::default();
        let scanning = |indexing: &Indexing| indexing.busy() && !indexing.scanned;
        let note = |indexing: &mut Indexing, message: Value| {
            indexing.note(lsp::progress(&message).map(|(kind, _)| kind))
        };
        let work = |kind: &str| json!({"method": "$/progress", "params": {"token": 1, "value": {"kind": kind, "title": "t"}}});
        assert_eq!(note(&mut indexing, work("begin")), ProgressUpdate::Changed);
        assert!(scanning(&indexing));
        assert_eq!(note(&mut indexing, work("report")), ProgressUpdate::Report);
        let log = json!({"method": "window/logMessage"});
        assert_eq!(note(&mut indexing, log), ProgressUpdate::Other);
        assert_eq!(note(&mut indexing, work("end")), ProgressUpdate::Changed);
        assert!(!indexing.busy() && indexing.scanned);
        // Работа после скана: сервер занят, но вопросы не ждут.
        note(&mut indexing, work("begin"));
        assert!(indexing.busy() && !scanning(&indexing));
        note(&mut indexing, work("end"));
        note(&mut indexing, work("end"));
        assert!(!indexing.busy());
    }

    #[test]
    fn type_hierarchy_is_offered_by_true_or_options() {
        let offers = |provider: Value| {
            offers_hierarchy(&json!({"capabilities": {"typeHierarchyProvider": provider}}))
        };
        assert!(offers(json!(true)) && offers(json!({"workDoneProgress": false})));
        assert!(!offers(json!(false)) && !offers(Value::Null));
        assert!(!offers_hierarchy(&json!({"capabilities": {}})));
    }

    /// `semanticTokensProvider` - `SemanticTokensOptions` или `SemanticTokensRegistrationOptions`,
    /// `full` - `true` или `{"delta": ...}`.
    #[test]
    fn legend_is_taken_only_from_a_full_token_provider() {
        let legend = |provider: Value| {
            let capabilities = json!({"semanticTokensProvider": provider});

            super::legend(&serde_json::from_value(capabilities).unwrap())
        };
        let types = json!({"tokenTypes": ["class", "nothing-known"], "tokenModifiers": []});
        let full = legend(json!({"full": true, "legend": types}));
        assert_eq!(full.len(), 2);
        assert_eq!(full[0], crate::lang::semantic_tokens::class("class"));
        assert_eq!(full[1], None);
        let delta = legend(json!({"full": {"delta": true}, "legend": types}));
        assert_eq!(delta.len(), 2);
        let registered = legend(json!({"documentSelector": [{"language": "php"}],
            "full": true, "legend": types, "id": "tokens"}));
        assert_eq!(registered.len(), 2);
        assert!(legend(json!({"range": true, "legend": types})).is_empty());
        assert!(legend(json!({"full": false, "legend": types})).is_empty());
    }
}
