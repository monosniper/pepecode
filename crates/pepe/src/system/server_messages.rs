//! Сообщения сервера языка и ему: уведомления, ответы на вопросы и события.

use std::{
    ffi::OsString,
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::Arc,
};

use lsp_types::{
    CodeAction, CodeActionOrCommand, CompletionResponse, DidChangeTextDocumentParams,
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, DocumentSymbolResponse, Hover,
    InlayHint, PublishDiagnosticsParams, SignatureHelp, TextDocumentContentChangeEvent,
    TextDocumentIdentifier, TextDocumentItem, TypeHierarchyItem, VersionedTextDocumentIdentifier,
    notification::{
        DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, Notification,
        PublishDiagnostics,
    },
};
use pepe_core::Snapshot;
use pepe_lib::{
    diag::Problem,
    lang::{semantic_tokens::Token, syntax::HighlightKind},
    lsp::{
        self, Progress,
        problems::problems,
        server_features::{ServerFeatures, offers_hierarchy, token_kinds},
    },
};
use pepe_ui::text::{Phrase, UiText, t};
use serde_json::{Value, json};

/// Как запустить сервер языка.
#[derive(Clone, Debug)]
pub struct ServerStart {
    pub root: PathBuf,
    pub command: Vec<OsString>,
    /// Настройки, которые сервер получает в приветствии.
    pub options: Option<Value>,
}

/// Уведомление серверу языка о тексте.
#[derive(Clone, Debug)]
pub enum DocumentNotice {
    Open {
        text: Snapshot,
        /// Имя языка, принятое в протоколе.
        language: &'static str,
    },
    Change {
        text: Snapshot,
        /// Правка прошлого отправленного текста; `None` - текст отправляется целиком.
        part: Option<TextDocumentContentChangeEvent>,
    },
    Close(PathBuf),
}

impl DocumentNotice {
    pub fn path(&self) -> &Path {
        match self {
            DocumentNotice::Open { text, .. } | DocumentNotice::Change { text, .. } => text.path(),
            DocumentNotice::Close(path) => path,
        }
    }

    /// Сообщение серверу; `version` - номер версии текста у него. Большой текст собирается здесь, а
    /// не при создании уведомления.
    pub fn into_message(self, version: i32) -> Value {
        let uri = lsp::uri(self.path());
        match self {
            DocumentNotice::Open { text, language } => {
                let language = language.to_owned();
                let text_document = TextDocumentItem::new(uri, language, version, text.text());

                notification::<DidOpenTextDocument>(&DidOpenTextDocumentParams { text_document })
            }
            DocumentNotice::Change { text, part } => {
                let full_text = || TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: text.text(),
                };

                notification::<DidChangeTextDocument>(&DidChangeTextDocumentParams {
                    text_document: VersionedTextDocumentIdentifier::new(uri, version),
                    content_changes: vec![part.unwrap_or_else(full_text)],
                })
            }
            DocumentNotice::Close(_) => {
                let text_document = TextDocumentIdentifier::new(uri);

                notification::<DidCloseTextDocument>(&DidCloseTextDocumentParams { text_document })
            }
        }
    }
}

/// Сообщение с уведомлением `N`.
pub fn notification<N: Notification>(params: &N::Params) -> Value {
    json!({"jsonrpc": "2.0", "method": N::METHOD, "params": params})
}

/// Ответ сервера языка, разобранный по типу вопроса. Позиции в строках считаются в единицах UTF-16.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerAnswer {
    /// Файл, строка и позиция.
    Locations(Vec<(PathBuf, usize, usize)>),
    Hover(Option<Hover>),
    Completions(Option<CompletionResponse>),
    Signature(Option<SignatureHelp>),
    Fixes(Vec<CodeActionOrCommand>),
    ResolvedFix(Option<Box<CodeAction>>),
    Inlays(Inlays),
    Symbols(Option<Arc<DocumentSymbolResponse>>),
    TypeHierarchy(Vec<TypeHierarchyItem>),
    Tokens(Arc<[Token]>),
}

/// Подсказки в коде. Обёртка нужна, чтобы их сравнивать: типы протокола этого не умеют.
#[derive(Clone, Debug)]
pub struct Inlays(pub Vec<InlayHint>);

impl PartialEq for Inlays {
    fn eq(&self, other: &Self) -> bool {
        json!(self.0) == json!(other.0)
    }
}

/// Ответ сервера языка или его текст отказа. Очередь работ сохраняет только ответы.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerReply(pub Result<Arc<ServerAnswer>, String>);

/// Возможности, которые объявил сервер.
#[derive(Debug, Default)]
pub struct KnownServerFeatures {
    pub features: ServerFeatures,
    /// Класс цвета каждого типа токенов. Пусто - сервер токенов не даёт.
    pub legend: Arc<[Option<HighlightKind>]>,
}

/// Что приходит от процесса сервера без вопроса.
#[derive(Debug)]
pub enum ServerEvent {
    /// Сервер ответил на приветствие и готов к вопросам.
    Ready(Box<KnownServerFeatures>),
    /// Сервер ответил на приветствие отказом.
    InitializeFailed(String),
    NotStarted(String),
    /// Ход работы, её метка и выполненная доля в процентах.
    Progress(Progress, String, Option<u64>),
    /// Замечания к файлу; без ревизии - сервер читал файл с диска.
    Problems {
        path: PathBuf,
        revision: Option<u64>,
        problems: Vec<Problem>,
    },
    Exited,
}

/// Текст отказа из ответа `message`.
pub fn refusal(message: &Value) -> Option<String> {
    let reason = message.get("error")?.get("message").and_then(Value::as_str);

    Some(Phrase::ServerSays(&reason.unwrap_or(t(UiText::NoExplanation))).to_string())
}

impl ServerEvent {
    /// Разбирает ответ на приветствие.
    pub fn from_initialize(message: &mut Value) -> ServerEvent {
        if let Some(refusal) = refusal(message) {
            return ServerEvent::InitializeFailed(refusal);
        }
        let result = message.get_mut("result").map(Value::take);
        let result = result.unwrap_or_default();
        let hierarchy = offers_hierarchy(&result);
        let answer = lsp::parse::<lsp_types::request::Initialize>(result);
        let capabilities = answer.map(|answer| answer.capabilities).unwrap_or_default();
        let features = ServerFeatures {
            hierarchy,
            ..ServerFeatures::of(&capabilities)
        };
        let legend = token_kinds(&capabilities).into();

        ServerEvent::Ready(Box::new(KnownServerFeatures { features, legend }))
    }

    /// Разбирает уведомление; `None` - редактору оно не нужно. `document_revision` говорит, какой
    /// текст открыт у сервера под этим путём; `Break` - версия уже другая, и замечания к ней не
    /// нужны.
    pub fn from_notification(
        message: &mut Value,
        document_revision: impl FnOnce(&Path, Option<i32>) -> ControlFlow<(), Option<u64>>,
    ) -> Option<ServerEvent> {
        if let Some((kind, percent)) = lsp::progress(message) {
            return Some(ServerEvent::Progress(
                kind,
                lsp::progress_token(message),
                percent,
            ));
        }
        if message.get("method")? != PublishDiagnostics::METHOD {
            return None;
        }
        let params = message.get_mut("params").map(Value::take);
        let params = serde_json::from_value::<PublishDiagnosticsParams>(params.unwrap_or_default())
            .inspect_err(|error| log!("замечания не по протоколу: {error}"))
            .ok()?;
        let path = lsp::path(params.uri.as_str())?;
        let ControlFlow::Continue(revision) = document_revision(&path, params.version) else {
            return None;
        };
        let problems = problems(params.diagnostics);

        Some(ServerEvent::Problems {
            path,
            revision,
            problems,
        })
    }
}
