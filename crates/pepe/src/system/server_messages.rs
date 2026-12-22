//! Разговор с сервером языка: что ему говорят и что он отвечает.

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

/// Каким запустить сервер языка.
#[derive(Clone, Debug)]
pub struct ServerStart {
    pub root: PathBuf,
    pub command: Vec<OsString>,
    /// Настройки сервера в приветствии.
    pub options: Option<Value>,
}

/// Уведомление серверу языка о тексте.
#[derive(Clone, Debug)]
pub enum DocumentNotice {
    Open {
        text: Snapshot,
        /// Имя языка по протоколу.
        language: &'static str,
    },
    Change {
        text: Snapshot,
        /// Правка от прошлого присланного текста; `None` - текст уходит целиком.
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

    /// Письмо серверу; `version` - номер текста у него. Большой текст собирается здесь.
    pub fn into_message(self, version: i32) -> Value {
        let uri = lsp::uri(self.path());
        match self {
            DocumentNotice::Open { text, language } => {
                let language = language.to_owned();
                let text_document = TextDocumentItem::new(uri, language, version, text.text());

                notification::<DidOpenTextDocument>(&DidOpenTextDocumentParams { text_document })
            }
            DocumentNotice::Change { text, part } => {
                let whole = || TextDocumentContentChangeEvent {
                    range: None,
                    range_length: None,
                    text: text.text(),
                };

                notification::<DidChangeTextDocument>(&DidChangeTextDocumentParams {
                    text_document: VersionedTextDocumentIdentifier::new(uri, version),
                    content_changes: vec![part.unwrap_or_else(whole)],
                })
            }
            DocumentNotice::Close(_) => {
                let text_document = TextDocumentIdentifier::new(uri);

                notification::<DidCloseTextDocument>(&DidCloseTextDocumentParams { text_document })
            }
        }
    }
}

/// Письмо с уведомлением `N`.
pub fn notification<N: Notification>(params: &N::Params) -> Value {
    json!({"jsonrpc": "2.0", "method": N::METHOD, "params": params})
}

/// Ответ сервера языка, разобранный по виду вопроса; позиции в строках - в единицах UTF-16.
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

/// Подсказки в коде; типы протокола сравнивать их не умеют.
#[derive(Clone, Debug)]
pub struct Inlays(pub Vec<InlayHint>);

impl PartialEq for Inlays {
    fn eq(&self, other: &Self) -> bool {
        json!(self.0) == json!(other.0)
    }
}

/// Ответ сервера языка; отказ - его слова. Очередь работ помнит только ответы.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerReply(pub Result<Arc<ServerAnswer>, String>);

/// Что сервер объявил о себе.
#[derive(Debug, Default)]
pub struct KnownServerFeatures {
    pub features: ServerFeatures,
    /// Класс цвета каждого вида токенов; пусто - токенов он не даёт.
    pub legend: Arc<[Option<HighlightKind>]>,
}

/// Что прислал процесс сервера сам.
#[derive(Debug)]
pub enum ServerEvent {
    /// Сервер готов к вопросам.
    Ready(Box<KnownServerFeatures>),
    /// Сервер ответил на приветствие отказом.
    InitializeFailed(String),
    /// Процесс не запустился.
    NotStarted(String),
    /// Ход работы с меткой и её доля в процентах.
    Progress(Progress, String, Option<u64>),
    /// Замечания к файлу; `None` - сервер читал его с диска.
    Problems {
        path: PathBuf,
        revision: Option<u64>,
        problems: Vec<Problem>,
    },
    /// Процесс кончился.
    Exited,
}

/// Слова сервера об отказе в ответе `message`.
pub fn refusal(message: &Value) -> Option<String> {
    let said = message.get("error")?.get("message").and_then(Value::as_str);

    Some(Phrase::ServerSays(&said.unwrap_or(t(UiText::NoExplanation))).to_string())
}

impl ServerEvent {
    /// Ответ `message` на приветствие.
    pub fn from_initialize(message: &mut Value) -> ServerEvent {
        if let Some(refusal) = refusal(message) {
            return ServerEvent::InitializeFailed(refusal);
        }
        let result = message.get_mut("result").map(Value::take);
        let result = result.unwrap_or_default();
        let hierarchy = offers_hierarchy(&result);
        let answer = lsp::parse::<lsp_types::request::Initialize>(result);
        let said = answer.map(|answer| answer.capabilities).unwrap_or_default();
        let own = ServerFeatures {
            hierarchy,
            ..ServerFeatures::of(&said)
        };
        let legend = token_kinds(&said).into();

        ServerEvent::Ready(Box::new(KnownServerFeatures {
            features: own,
            legend,
        }))
    }

    /// Уведомление `message`, если оно нужно редактору. `known` - какой текст сервер держит под
    /// этим путём и версией; `Break` - версия другая, замечания к ней не нужны.
    pub fn from_notification(
        message: &mut Value,
        known: impl FnOnce(&Path, Option<i32>) -> ControlFlow<(), Option<u64>>,
    ) -> Option<ServerEvent> {
        if let Some((kind, done)) = lsp::progress(message) {
            return Some(ServerEvent::Progress(
                kind,
                lsp::progress_token(message),
                done,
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
        let ControlFlow::Continue(revision) = known(&path, params.version) else {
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
