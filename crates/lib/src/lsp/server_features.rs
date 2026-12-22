//! Что сервер объявил в ответе на `initialize`: возможности и легенда токенов.

use lsp_types::{OneOf, SemanticTokensFullOptions, SemanticTokensServerCapabilities};
use serde_json::Value;

use super::sync;

/// Что сервер объявил в ответе на `initialize`, кроме легенды токенов.
#[derive(Debug, Default)]
pub struct ServerFeatures {
    /// Единицы позиций правок диапазонами; `None` - сервер принимает только весь текст.
    pub sync: Option<sync::PositionEncoding>,
    /// Символы, набор которых спрашивает параметры вызова; `None` - сервер их не подсказывает.
    pub signature: Option<Vec<char>>,
    /// Сервер отдаёт структуру файла (`documentSymbol`).
    pub symbols: bool,
    /// Сервер отдаёт действия у места (`codeAction`).
    pub actions: bool,
    /// Сервер отдаёт подсказки в коде (`inlayHint`).
    pub inlays: bool,
    /// Сервер отдаёт иерархию типов (`typeHierarchyProvider`): по ней у методов значки.
    pub hierarchy: bool,
}

impl ServerFeatures {
    /// Возможности, объявленные сервером в ответе на `initialize`.
    pub fn of(capabilities: &lsp_types::ServerCapabilities) -> Self {
        let signature = (capabilities.signature_help_provider.as_ref()).map(|provider| {
            (provider.trigger_characters.iter().flatten())
                .filter_map(|it| it.chars().next())
                .collect()
        });
        let actions = match capabilities.code_action_provider {
            Some(lsp_types::CodeActionProviderCapability::Simple(offered)) => offered,
            Some(lsp_types::CodeActionProviderCapability::Options(_)) => true,
            None => false,
        };

        Self {
            sync: sync::incremental(capabilities),
            signature,
            symbols: matches!(
                capabilities.document_symbol_provider,
                Some(OneOf::Left(true) | OneOf::Right(_))
            ),
            actions,
            inlays: matches!(
                capabilities.inlay_hint_provider,
                Some(OneOf::Left(true) | OneOf::Right(_))
            ),
            hierarchy: false,
        }
    }
}

/// Объявил ли сервер в ответе `result` на `initialize` иерархию типов: `lsp-types` 0.97 этого
/// поля не знает.
pub fn offers_hierarchy(result: &Value) -> bool {
    match result.pointer("/capabilities/typeHierarchyProvider") {
        Some(Value::Bool(offered)) => *offered,
        Some(Value::Object(_)) => true,
        _ => false,
    }
}

/// Классы цвета видов семантических токенов сервера с возможностями `capabilities`; пусто -
/// сервер их не даёт или не умеет отдавать весь файл сразу.
pub fn token_kinds(
    capabilities: &lsp_types::ServerCapabilities,
) -> Vec<Option<crate::lang::syntax::HighlightKind>> {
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
        .map(|kind| crate::lang::semantic_tokens::highlight_kind(kind.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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

            super::token_kinds(&serde_json::from_value(capabilities).unwrap())
        };
        let types = json!({"tokenTypes": ["class", "nothing-known"], "tokenModifiers": []});
        let full = legend(json!({"full": true, "legend": types}));
        assert_eq!(full.len(), 2);
        assert_eq!(
            full[0],
            crate::lang::semantic_tokens::highlight_kind("class")
        );
        assert_eq!(full[1], None);
        let delta = legend(json!({"full": {"delta": true}, "legend": types}));
        assert_eq!(delta.len(), 2);
        let registered = legend(json!({"documentSelector": [{"language": "php"}],
            "full": true, "legend": types, "id": "tokens"}));
        assert_eq!(registered.len(), 2);
        assert!(legend(json!({"range": true, "legend": types})).is_empty());
        assert!(legend(json!({"full": false, "legend": types})).is_empty());
    }

    #[test]
    fn abilities_are_read_from_the_initialize_answer() {
        let of = |capabilities: Value| {
            let answer = json!({"capabilities": capabilities});
            let answer = crate::lsp::parse::<lsp_types::request::Initialize>(answer).unwrap();

            ServerFeatures::of(&answer.capabilities)
        };
        let features = of(json!({
            "signatureHelpProvider": {"triggerCharacters": ["(", ","]},
            "documentSymbolProvider": {"label": "x"},
            "codeActionProvider": {"codeActionKinds": ["quickfix"]},
            "inlayHintProvider": {"resolveProvider": false},
        }));
        assert_eq!(features.signature, Some(vec!['(', ',']));
        assert!(features.symbols && features.sync.is_none());
        assert!(features.actions && features.inlays);
        let bare = of(json!({
            "documentSymbolProvider": false,
            "codeActionProvider": false,
            "inlayHintProvider": {"documentSelector": null},
        }));
        assert!(bare.signature.is_none() && !bare.symbols && !bare.actions);
        assert!(bare.inlays, "параметры регистрации - тоже согласие");
        let simple = of(json!({"codeActionProvider": true, "inlayHintProvider": true}));
        assert!(simple.actions && simple.inlays);
    }
}
