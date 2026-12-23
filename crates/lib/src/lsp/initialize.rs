//! Параметры запроса `initialize`, который редактор первым шлёт языковому серверу.

use std::path::Path;

use lsp_types::{
    ClientCapabilities, CompletionClientCapabilities, CompletionItemCapability,
    DocumentSymbolClientCapabilities, GotoCapability, InitializeParams,
    InlayHintClientCapabilities, PrepareSupportDefaultBehavior, RenameClientCapabilities,
    SemanticTokenType, SemanticTokensClientCapabilities, SemanticTokensClientCapabilitiesRequests,
    SemanticTokensFullOptions, TextDocumentClientCapabilities, TokenFormat,
    TypeHierarchyClientCapabilities, WindowClientCapabilities, WorkspaceFolder,
};
use serde_json::Value;

/// Параметры запроса `initialize`: какие ответы сервера редактор понимает и настройки сервера
/// `options`. Устаревший `rootUri` нужен серверам без `workspaceFolders`.
#[allow(deprecated)]
pub fn params(root: &Path, options: Option<Value>) -> InitializeParams {
    const TOKEN_TYPES: [&str; 23] = [
        "namespace",
        "class",
        "interface",
        "enum",
        "type",
        "typeParameter",
        "parameter",
        "variable",
        "property",
        "function",
        "method",
        "decorator",
        "enumMember",
        "keyword",
        "comment",
        "string",
        "number",
        "macro",
        "struct",
        "event",
        "operator",
        "modifier",
        "regexp",
    ];
    let goto_capability = Some(GotoCapability {
        link_support: Some(true),
        ..Default::default()
    });
    let text_document = TextDocumentClientCapabilities {
        completion: Some(CompletionClientCapabilities {
            completion_item: Some(CompletionItemCapability {
                snippet_support: Some(true),
                ..Default::default()
            }),
            ..Default::default()
        }),
        semantic_tokens: Some(SemanticTokensClientCapabilities {
            requests: SemanticTokensClientCapabilitiesRequests {
                full: Some(SemanticTokensFullOptions::Bool(true)),
                range: None,
            },
            token_types: TOKEN_TYPES.map(SemanticTokenType::new).into(),
            formats: vec![TokenFormat::RELATIVE],
            ..Default::default()
        }),
        definition: goto_capability,
        implementation: goto_capability,
        inlay_hint: Some(InlayHintClientCapabilities {
            dynamic_registration: Some(false),
            resolve_support: None,
        }),
        rename: Some(RenameClientCapabilities {
            prepare_support: Some(true),
            prepare_support_default_behavior: Some(PrepareSupportDefaultBehavior::IDENTIFIER),
            ..Default::default()
        }),
        document_symbol: Some(DocumentSymbolClientCapabilities {
            hierarchical_document_symbol_support: Some(true),
            ..Default::default()
        }),
        type_hierarchy: Some(TypeHierarchyClientCapabilities {
            dynamic_registration: Some(false),
        }),
        ..Default::default()
    };

    InitializeParams {
        process_id: Some(std::process::id()),
        initialization_options: options,
        root_uri: Some(super::uri(root)),
        workspace_folders: Some(vec![WorkspaceFolder {
            uri: super::uri(root),
            name: "project".into(),
        }]),
        capabilities: ClientCapabilities {
            window: Some(WindowClientCapabilities {
                work_done_progress: Some(true),
                ..Default::default()
            }),
            text_document: Some(text_document),
            ..Default::default()
        },
        ..Default::default()
    }
}
