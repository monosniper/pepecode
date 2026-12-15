//! Разбор того, что присылает языковой сервер: ответы на вопросы, ход индексации, замечания,
//! легенда токенов.

use lsp_types::{
    GotoDefinitionResponse, SemanticTokensFullOptions, SemanticTokensServerCapabilities,
    request::{GotoDefinition, References},
};
use serde_json::Value;

use super::Places;
use pepe_lib::lsp;

/// Ответ `result` на вопрос о местах `method`: использования - список мест, определение и
/// реализации - одно место, список мест или связей.
pub(crate) fn places(method: Places, result: Value) -> Option<GotoDefinitionResponse> {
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
pub(crate) fn offers_hierarchy(result: &Value) -> bool {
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
        .map(|kind| crate::lang::parse::semantic_tokens::class(kind.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::Indexing;
    use super::*;
    use crate::lsp::language_servers::ProgressUpdate;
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
        assert_eq!(full[0], crate::lang::parse::semantic_tokens::class("class"));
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
