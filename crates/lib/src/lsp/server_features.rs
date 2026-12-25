//! Возможности, которые сервер объявил в ответе на `initialize`, и классы цвета его семантических
//! токенов.

use lsp_types::{
    HoverProviderCapability, ImplementationProviderCapability, OneOf, SemanticTokensFullOptions,
    SemanticTokensServerCapabilities, TextDocumentSyncCapability, TextDocumentSyncKind,
    TextDocumentSyncSaveOptions,
};
use serde_json::Value;

use super::sync;

/// Что сервер объявил в ответе на `initialize`, кроме легенды токенов.
#[derive(Debug, Default)]
pub struct ServerFeatures {
    /// Принимает правки диапазонами; иначе - только весь текст.
    pub accepts_ranges: bool,
    /// Ждёт сообщения о записи файла (`didSave`), и нужен ли в нём текст.
    pub save: Option<SaveNotice>,
    /// Символы, после набора которых нужно спросить о параметрах вызова; `None` - сервер их не
    /// подсказывает.
    pub signature: Option<Vec<char>>,
    /// Сервер находит определение, использования и реализации, рассказывает о слове под указателем
    /// и дополняет набранное.
    pub definition: bool,
    pub references: bool,
    pub implementation: bool,
    pub hover: bool,
    pub completion: bool,
    /// Сервер отдаёт структуру файла (`documentSymbol`).
    pub symbols: bool,
    /// Сервер ищет символы по всему проекту (`workspace/symbol`).
    pub project_symbols: bool,
    /// Сервер отдаёт действия в месте кода (`codeAction`).
    pub actions: bool,
    /// Сервер отдаёт подсказки в коде (`inlayHint`).
    pub inlays: bool,
    /// Сервер переименовывает символы (`rename`).
    pub rename: bool,
    /// Сервер говорит, что переименует в этом месте (`prepareRename`).
    pub prepare_rename: bool,
    /// Сервер форматирует файл (`formatting`) и его часть (`rangeFormatting`).
    pub formats: bool,
    pub formats_ranges: bool,
    /// Сервер отдаёт иерархию типов (`typeHierarchyProvider`): с ней у методов показываются значки.
    pub hierarchy: bool,
}

/// Что сервер хочет знать о записанном файле.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveNotice {
    pub includes_text: bool,
}

/// Одним номером (`TextDocumentSyncKind`) сервер соглашается на все уведомления о тексте.
fn save_notice(sync: Option<&TextDocumentSyncCapability>) -> Option<SaveNotice> {
    let includes_text = match sync? {
        TextDocumentSyncCapability::Kind(kind) => {
            (*kind != TextDocumentSyncKind::NONE).then_some(false)
        }
        TextDocumentSyncCapability::Options(options) => match options.save.as_ref()? {
            TextDocumentSyncSaveOptions::Supported(is_wanted) => is_wanted.then_some(false),
            TextDocumentSyncSaveOptions::SaveOptions(options) => {
                Some(options.include_text == Some(true))
            }
        },
    };

    includes_text.map(|includes_text| SaveNotice { includes_text })
}

impl ServerFeatures {
    pub fn of(capabilities: &lsp_types::ServerCapabilities) -> Self {
        let signature = (capabilities.signature_help_provider.as_ref()).map(|provider| {
            (provider.trigger_characters.iter().flatten())
                .filter_map(|it| it.chars().next())
                .collect()
        });
        let actions = match capabilities.code_action_provider {
            Some(lsp_types::CodeActionProviderCapability::Simple(is_offered)) => is_offered,
            Some(lsp_types::CodeActionProviderCapability::Options(_)) => true,
            None => false,
        };

        Self {
            accepts_ranges: sync::accepts_ranges(capabilities),
            save: save_notice(capabilities.text_document_sync.as_ref()),
            signature,
            definition: matches!(
                capabilities.definition_provider,
                Some(OneOf::Left(true) | OneOf::Right(_))
            ),
            references: matches!(
                capabilities.references_provider,
                Some(OneOf::Left(true) | OneOf::Right(_))
            ),
            implementation: matches!(
                capabilities.implementation_provider,
                Some(
                    ImplementationProviderCapability::Simple(true)
                        | ImplementationProviderCapability::Options(_)
                )
            ),
            hover: matches!(
                capabilities.hover_provider,
                Some(HoverProviderCapability::Simple(true) | HoverProviderCapability::Options(_))
            ),
            completion: capabilities.completion_provider.is_some(),
            symbols: matches!(
                capabilities.document_symbol_provider,
                Some(OneOf::Left(true) | OneOf::Right(_))
            ),
            project_symbols: matches!(
                capabilities.workspace_symbol_provider,
                Some(OneOf::Left(true) | OneOf::Right(_))
            ),
            actions,
            inlays: matches!(
                capabilities.inlay_hint_provider,
                Some(OneOf::Left(true) | OneOf::Right(_))
            ),
            rename: matches!(
                capabilities.rename_provider,
                Some(OneOf::Left(true) | OneOf::Right(_))
            ),
            prepare_rename: matches!(
                &capabilities.rename_provider,
                Some(OneOf::Right(options)) if options.prepare_provider == Some(true)
            ),
            formats: matches!(
                capabilities.document_formatting_provider,
                Some(OneOf::Left(true) | OneOf::Right(_))
            ),
            formats_ranges: matches!(
                capabilities.document_range_formatting_provider,
                Some(OneOf::Left(true) | OneOf::Right(_))
            ),
            hierarchy: false,
        }
    }
}

/// Объявил ли сервер иерархию типов в ответе `result` на `initialize`. Поле читается отдельно,
/// потому что в `lsp-types` 0.97 его нет.
pub fn offers_hierarchy(result: &Value) -> bool {
    match result.pointer("/capabilities/typeHierarchyProvider") {
        Some(Value::Bool(is_offered)) => *is_offered,
        Some(Value::Object(_)) => true,
        _ => false,
    }
}

/// Классы цвета для видов семантических токенов сервера. Список пуст, если сервер токенов не даёт
/// или не умеет отдавать их сразу для всего файла.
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

    /// Сервер задаёт `semanticTokensProvider` в виде `SemanticTokensOptions` или
    /// `SemanticTokensRegistrationOptions`, а `full` - как `true` или `{"delta": ...}`.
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
        let features_of = |capabilities: Value| {
            let answer = json!({"capabilities": capabilities});
            let answer = crate::lsp::parse::<lsp_types::request::Initialize>(answer).unwrap();

            ServerFeatures::of(&answer.capabilities)
        };
        let features = features_of(json!({
            "signatureHelpProvider": {"triggerCharacters": ["(", ","]},
            "documentSymbolProvider": {"label": "x"},
            "workspaceSymbolProvider": {"resolveProvider": true},
            "codeActionProvider": {"codeActionKinds": ["quickfix"]},
            "inlayHintProvider": {"resolveProvider": false},
        }));
        assert_eq!(features.signature, Some(vec!['(', ',']));
        assert!(features.symbols && features.project_symbols && !features.accepts_ranges);
        assert!(features.actions && features.inlays);
        let bare = features_of(json!({
            "documentSymbolProvider": false,
            "workspaceSymbolProvider": false,
            "codeActionProvider": false,
            "inlayHintProvider": {"documentSelector": null},
        }));
        assert!(bare.signature.is_none() && !bare.symbols && !bare.actions);
        assert!(!bare.project_symbols && !features_of(json!({})).project_symbols);
        assert!(!bare.definition && !bare.references && !bare.implementation);
        assert!(!bare.hover && !bare.completion);
        let places = features_of(json!({
            "definitionProvider": true,
            "referencesProvider": {"workDoneProgress": true},
            "implementationProvider": true,
            "hoverProvider": true,
            "completionProvider": {"triggerCharacters": ["."]},
        }));
        assert!(places.definition && places.references && places.implementation);
        assert!(places.hover && places.completion);
        assert!(bare.inlays, "параметры регистрации - тоже согласие");
        let simple = features_of(json!({"codeActionProvider": true, "inlayHintProvider": true}));
        assert!(simple.actions && simple.inlays);
        let save = |sync: Value| {
            let notice = features_of(json!({"textDocumentSync": sync})).save;

            notice.map(|notice| notice.includes_text)
        };
        assert_eq!(save(json!(2)), Some(false));
        assert_eq!([save(json!(0)), save(json!({"change": 2}))], [None, None]);
        assert_eq!(save(json!({"save": false})), None);
        assert_eq!(save(json!({"save": {}})), Some(false));
        assert_eq!(save(json!({"save": {"includeText": true}})), Some(true));
        let rename = |provider: Value| {
            let features = features_of(json!({"renameProvider": provider}));

            (features.rename, features.prepare_rename)
        };
        assert_eq!(rename(json!(false)), (false, false));
        assert_eq!(rename(json!(true)), (true, false));
        assert_eq!(rename(json!({})), (true, false));
        assert_eq!(rename(json!({"prepareProvider": true})), (true, true));
    }
}
