//! Параметры запроса `initialize`, который редактор первым шлёт языковому серверу.

use std::path::Path;

use lsp_types::{
    ClientCapabilities, CodeActionCapabilityResolveSupport, CodeActionClientCapabilities,
    CodeActionKind, CodeActionKindLiteralSupport, CodeActionLiteralSupport,
    CompletionClientCapabilities, CompletionItemCapability,
    DidChangeWatchedFilesClientCapabilities, DocumentFormattingClientCapabilities,
    DocumentRangeFormattingClientCapabilities, DocumentSymbolClientCapabilities, GotoCapability,
    HoverClientCapabilities, InitializeParams, InlayHintClientCapabilities, MarkupKind,
    ParameterInformationSettings, PrepareSupportDefaultBehavior,
    PublishDiagnosticsClientCapabilities, RenameClientCapabilities, SemanticTokenType,
    SemanticTokensClientCapabilities, SemanticTokensClientCapabilitiesRequests,
    SemanticTokensFullOptions, SignatureHelpClientCapabilities, SignatureInformationSettings,
    TextDocumentClientCapabilities, TextDocumentSyncClientCapabilities, TokenFormat,
    TypeHierarchyClientCapabilities, WindowClientCapabilities, WorkspaceClientCapabilities,
    WorkspaceFolder,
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
        synchronization: Some(TextDocumentSyncClientCapabilities {
            did_save: Some(true),
            ..Default::default()
        }),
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
        code_action: Some(CodeActionClientCapabilities {
            code_action_literal_support: Some(CodeActionLiteralSupport {
                code_action_kind: CodeActionKindLiteralSupport {
                    value_set: vec![CodeActionKind::QUICKFIX.as_str().into()],
                },
            }),
            data_support: Some(true),
            resolve_support: Some(CodeActionCapabilityResolveSupport {
                properties: vec!["edit".into()],
            }),
            ..Default::default()
        }),
        // Без разметки сервер шлёт простой текст, а он читается как Markdown.
        hover: Some(HoverClientCapabilities {
            content_format: Some(vec![MarkupKind::Markdown, MarkupKind::PlainText]),
            ..Default::default()
        }),
        signature_help: Some(SignatureHelpClientCapabilities {
            signature_information: Some(SignatureInformationSettings {
                documentation_format: Some(vec![MarkupKind::Markdown, MarkupKind::PlainText]),
                parameter_information: Some(ParameterInformationSettings {
                    label_offset_support: Some(true),
                }),
                ..Default::default()
            }),
            ..Default::default()
        }),
        // Свои данные замечания сервер получает обратно с вопросом об исправлениях.
        publish_diagnostics: Some(PublishDiagnosticsClientCapabilities {
            data_support: Some(true),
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
        formatting: Some(DocumentFormattingClientCapabilities {
            dynamic_registration: Some(false),
        }),
        range_formatting: Some(DocumentRangeFormattingClientCapabilities {
            dynamic_registration: Some(false),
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
            workspace: Some(WorkspaceClientCapabilities {
                did_change_watched_files: Some(DidChangeWatchedFilesClientCapabilities {
                    dynamic_registration: Some(true),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Без этой возможности серверы отдают структуру списком: без вложенности и мест имён.
    #[test]
    fn outline_is_asked_as_a_tree() {
        let params = serde_json::to_value(params(Path::new("/p"), None)).unwrap();
        let field = "/capabilities/textDocument/documentSymbol/hierarchicalDocumentSymbolSupport";
        assert_eq!(params.pointer(field), Some(&Value::Bool(true)));
        let field = "/capabilities/textDocument/publishDiagnostics/dataSupport";
        assert_eq!(params.pointer(field), Some(&Value::Bool(true)));
        let hover = params.pointer("/capabilities/textDocument/hover/contentFormat");
        assert_eq!(hover.map(|it| &it[0]), Some(&Value::from("markdown")));
        assert_eq!(params["rootUri"], "file:///p");
    }

    /// Без этой возможности серверы отвечают командами вместо исправлений или не отвечают ничем.
    #[test]
    fn fixes_are_asked_as_edits() {
        let params = serde_json::to_value(params(Path::new("/p"), None)).unwrap();
        let actions = &params["capabilities"]["textDocument"]["codeAction"];
        assert_eq!(
            actions["codeActionLiteralSupport"]["codeActionKind"]["valueSet"],
            serde_json::json!(["quickfix"])
        );
        assert_eq!(
            actions["resolveSupport"]["properties"],
            serde_json::json!(["edit"])
        );
        assert_eq!(actions["dataSupport"], true);
    }

    /// Без этой возможности серверы не регистрируют слежку и не узнают об изменениях закрытых
    /// файлов на диске.
    #[test]
    fn watched_files_are_registered_by_server() {
        let params = serde_json::to_value(params(Path::new("/p"), None)).unwrap();
        let field = "/capabilities/workspace/didChangeWatchedFiles/dynamicRegistration";
        assert_eq!(params.pointer(field), Some(&Value::Bool(true)));
    }
}
