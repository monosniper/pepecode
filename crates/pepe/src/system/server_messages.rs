//! Сообщения сервера языка и ему: уведомления, ответы на вопросы и события.

use std::{
    ffi::OsString,
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::Arc,
};

use lsp_types::{
    CodeAction, CodeActionOrCommand, DidChangeTextDocumentParams, DidChangeWatchedFilesParams,
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, DidSaveTextDocumentParams,
    DocumentSymbolResponse, FileChangeType, FileEvent, Hover, InlayHint, PublishDiagnosticsParams,
    SignatureHelp, TextDocumentContentChangeEvent, TextDocumentIdentifier, TextDocumentItem,
    TypeHierarchyItem, VersionedTextDocumentIdentifier,
    notification::{
        DidChangeTextDocument, DidChangeWatchedFiles, DidCloseTextDocument, DidOpenTextDocument,
        DidSaveTextDocument, Notification, PublishDiagnostics,
    },
};
use pepe_core::{Snapshot, TextPosition};
use pepe_lib::{
    diag::Problem,
    hints::breadcrumbs::Symbol,
    infra::failure::Failure,
    lang::{completion::Candidate, semantic_tokens::FileTokens, syntax::HighlightKind},
    lsp::{
        self, Progress,
        problems::problems,
        rename::{FileEdits, RenameTarget, UnsupportedEdit},
        server_features::{ServerFeatures, offers_hierarchy, token_kinds},
    },
    nav::{hierarchy::Type, symbols::ProjectSymbol},
};
use pepe_ui::text::UiText;
use serde_json::{Value, json};

/// Как запустить сервер языка.
#[derive(Clone, Debug)]
pub struct ServerStart {
    pub root: PathBuf,
    pub command: Vec<OsString>,
    /// Настройки, которые сервер получает в приветствии.
    pub options: Option<Value>,
    /// Начала меток работ, которые сервер заводит ради фоновых вопросов редактора.
    pub background_works: &'static [&'static str],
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
    /// Текст записан на диск; содержимое прикладывается, если сервер его просил.
    Save {
        path: PathBuf,
        text: Option<Snapshot>,
    },
    /// Файлы, которые сервер не держит открытыми, изменились на диске.
    WatchedFiles(Vec<(PathBuf, FileChangeType)>),
}

impl DocumentNotice {
    /// Путь открытого у сервера текста; `None` - уведомление не о нём.
    pub fn path(&self) -> Option<&Path> {
        match self {
            DocumentNotice::Open { text, .. } | DocumentNotice::Change { text, .. } => {
                Some(text.path())
            }
            DocumentNotice::Close(path) | DocumentNotice::Save { path, .. } => Some(path),
            DocumentNotice::WatchedFiles(_) => None,
        }
    }

    /// Сообщение серверу; `version` - номер версии текста у него. Большой текст собирается здесь, а
    /// не при создании уведомления.
    pub fn into_message(self, version: i32) -> Value {
        match self {
            DocumentNotice::Open { text, language } => {
                let (uri, language) = (lsp::uri(text.path()), language.to_owned());
                let text_document = TextDocumentItem::new(uri, language, version, text.text());

                notification::<DidOpenTextDocument>(&DidOpenTextDocumentParams { text_document })
            }
            DocumentNotice::Change { text, part } => {
                let uri = lsp::uri(text.path());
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
            DocumentNotice::Close(path) => {
                let text_document = TextDocumentIdentifier::new(lsp::uri(&path));

                notification::<DidCloseTextDocument>(&DidCloseTextDocumentParams { text_document })
            }
            DocumentNotice::Save { path, text } => {
                notification::<DidSaveTextDocument>(&DidSaveTextDocumentParams {
                    text_document: TextDocumentIdentifier::new(lsp::uri(&path)),
                    text: text.map(|text| text.text()),
                })
            }
            DocumentNotice::WatchedFiles(files) => {
                let changes = files.iter();
                let changes = changes.map(|(path, typ)| FileEvent::new(lsp::uri(path), *typ));
                let changes = changes.collect();

                notification::<DidChangeWatchedFiles>(&DidChangeWatchedFilesParams { changes })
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
    /// Варианты дополнения, готовые к показу.
    Completions(Vec<Candidate>),
    Signature(Option<SignatureHelp>),
    Fixes(Vec<CodeActionOrCommand>),
    ResolvedFix(Option<Box<CodeAction>>),
    Inlays(Inlays),
    Symbols(Option<Arc<DocumentSymbolResponse>>),
    /// Структура открытого текста; `None` - сервер её не дал.
    Outline(Option<FileStructure>),
    /// Символы проекта, лучшие первыми.
    ProjectSymbols(Vec<ProjectSymbol>),
    TypeHierarchy(Vec<TypeHierarchyItem>),
    Tokens(Arc<FileTokens>),
    RenameTarget(RenameTarget),
    /// Правки, которые форматируют текст: места в единицах UTF-16 и новый текст.
    Formatted(Vec<(TextPosition, TextPosition, String)>),
    /// Правки файлов, которые дают символу новое имя.
    Renamed(Result<Vec<FileEdits>, UnsupportedEdit>),
}

/// Структура открытого текста: части по порядку и типы с методами.
#[derive(Clone, Debug, PartialEq)]
pub struct FileStructure {
    /// Места - в символах текста, каким он был при вопросе.
    pub symbols: Arc<Vec<Symbol>>,
    /// Места - в единицах UTF-16.
    pub types: Arc<Vec<Type>>,
}

/// Подсказки в коде. Обёртка нужна, чтобы их сравнивать: типы протокола этого не умеют.
#[derive(Clone, Debug)]
pub struct Inlays(pub Vec<InlayHint>);

impl PartialEq for Inlays {
    fn eq(&self, other: &Self) -> bool {
        json!(self.0) == json!(other.0)
    }
}

/// Ответ сервера языка или его отказ. Очередь работ сохраняет только ответы.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerReply(pub Result<Arc<ServerAnswer>, Failure>);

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
    InitializeFailed(Failure),
    NotStarted(Failure),
    /// Ход работы, её метка и выполненная доля в процентах.
    Progress(Progress, String, Option<u64>),
    /// Чем занята работа с меткой `token`: приходит перед `Progress` и только в режиме отладки.
    WorkDescription {
        token: String,
        title: Option<String>,
        message: Option<String>,
    },
    /// Замечания к файлу; без ревизии - сервер читал файл с диска.
    Problems {
        path: PathBuf,
        revision: Option<u64>,
        problems: Vec<Problem>,
    },
    Exited,
}

/// Отказ из ответа `message`.
pub fn refusal(message: &Value) -> Option<Failure> {
    let reason = message.get("error")?.get("message").and_then(Value::as_str);

    Some(Failure::new(
        UiText::ServerRefused,
        reason.unwrap_or_default(),
    ))
}

impl ServerEvent {
    /// Название и пояснение работы из уведомления `$/progress`; `None` - в `message` их нет.
    pub fn work_description(message: &Value) -> Option<ServerEvent> {
        let (kind, _) = lsp::progress(message)?;
        let text = |name: &str| {
            let text = message.pointer("/params/value")?.get(name)?.as_str()?;

            Some(text.to_owned())
        };

        (kind != Progress::End).then(|| ServerEvent::WorkDescription {
            token: lsp::progress_token(message),
            title: text("title"),
            message: text("message"),
        })
    }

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
}

/// Уведомление сервера, разобранное без сверки с открытыми у него текстами.
pub enum ServerNotification {
    Progress(Progress, String, Option<u64>),
    /// Замечания к версии файла; без версии - сервер её не назвал.
    Problems {
        path: PathBuf,
        version: Option<i32>,
        problems: Vec<Problem>,
    },
}

impl ServerNotification {
    /// Разбирает уведомление `message`; `None` - редактору оно не нужно.
    pub fn parse(message: &mut Value) -> Option<Self> {
        if let Some((kind, percent)) = lsp::progress(message) {
            let token = lsp::progress_token(message);

            return Some(Self::Progress(kind, token, percent));
        }
        if message.get("method")? != PublishDiagnostics::METHOD {
            return None;
        }
        let params = message.get_mut("params").map(Value::take);
        let params = serde_json::from_value::<PublishDiagnosticsParams>(params.unwrap_or_default())
            .inspect_err(|error| log!("замечания не по протоколу: {error}"))
            .ok()?;

        Some(Self::Problems {
            path: lsp::path(params.uri.as_str())?,
            version: params.version,
            problems: problems(params.diagnostics),
        })
    }

    /// Событие для редактора. `document_revision` говорит, какой текст открыт у сервера под этим
    /// путём; `Break` - версия уже другая, и замечания к ней не нужны.
    pub fn into_event(
        self,
        document_revision: impl FnOnce(&Path, Option<i32>) -> ControlFlow<(), Option<u64>>,
    ) -> Option<ServerEvent> {
        match self {
            Self::Progress(kind, token, percent) => {
                Some(ServerEvent::Progress(kind, token, percent))
            }
            Self::Problems {
                path,
                version,
                problems,
            } => {
                let ControlFlow::Continue(revision) = document_revision(&path, version) else {
                    return None;
                };

                Some(ServerEvent::Problems {
                    path,
                    revision,
                    problems,
                })
            }
        }
    }
}
