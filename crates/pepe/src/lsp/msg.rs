//! Сообщения `Servers`: вопрос серверу о тексте по билету спрашивающего и ответы на него; ответ
//! `Need`, можно ли запускать сервер языка.

use std::{ops::Range, path::PathBuf};

use lsp_types::{
    CodeAction, CodeActionOrCommand, CompletionResponse, DocumentSymbolResponse, Hover, InlayHint,
    SignatureHelp,
};
use pepe_core::{Cursor, Snapshot};
use serde_json::Value;

use crate::app::ask::{Asker, Message, Ticket};
use crate::lang::{nav::code_nav::Step, syntax::Language};
use crate::lsp::language_servers::{Places, Servers};
use pepe_lib::lang::diag::Problem;
use pepe_lib::lsp::Call;

/// Сообщение языковым серверам.
#[derive(Debug)]
pub(crate) enum ServersMsg {
    /// Вопрос серверу языка о тексте `(question.file, question.revision)`; `scan` - только
    /// серверу, закончившему первый скан проекта. `fresh` - право второго ответа: ответил
    /// известным из кэша - свежий ответ сервера, если он другой, иначе отказ.
    Ask {
        question: Box<Question>,
        scan: bool,
        asker: Asker<Servers>,
        fresh: Option<Asker<Servers>>,
    },
    /// Спросивший снял свой ждущий вопрос вида `kind` с билетом `ticket`: он отменён у сервера,
    /// ответа на него нет.
    Cancel { kind: Cancelled, ticket: Ticket },
    /// Ответ `Need` о сервере языка.
    Answered(Ticket, crate::app::Answer),
    /// Поток "сервер языка": команда сервера модуля `module` готова (`None` - сервера нет) или
    /// не поставилась.
    Provided {
        module: usize,
        command: Result<Option<Vec<std::ffi::OsString>>, String>,
    },
    /// Поток сервера с номером запуска `id`: его сообщение.
    Reply { id: u64, message: Value },
    /// Поток сервера с номером запуска `id`: сервер завершился.
    Stopped { id: u64 },
}

impl Message for ServersMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(ServersMsg::Answered(ticket, answer))
    }
}

/// Вид вопроса, который спросивший снимает сам.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cancelled {
    /// Вариантов дополнения: список снят без выбора.
    Complete,
}

/// Вопрос серверу: всё о файле и месте на момент вопроса.
#[derive(Debug)]
pub(crate) struct Question {
    pub(crate) kind: Kind,
    pub(crate) language: Language,
    pub(crate) file: PathBuf,
    pub(crate) revision: u64,
    pub(crate) text: Snapshot,
    /// Строка и позиция в ней в единицах UTF-16, как их ждёт сервер.
    pub(crate) position: (usize, usize),
    /// Место вопроса в символах.
    pub(crate) at: Cursor,
}

impl Question {
    /// Вопрос вида `kind` о месте `at` снимка `text` текста языка `language`.
    pub(crate) fn of(text: Snapshot, language: Language, kind: Kind, at: Cursor) -> Self {
        let line = text.line(at.line);
        let before: String = line.chars().take(at.column).collect();

        Self {
            kind,
            language,
            file: text.path().to_owned(),
            revision: text.revision(),
            position: (at.line, before.encode_utf16().count()),
            text,
            at,
        }
    }
}

/// Точка редактора, у которой встанет список мест; `None` - у курсора.
pub(crate) type Spot = Option<(f64, f64)>;

/// Что спрашивают о месте в тексте.
#[derive(Debug)]
pub(crate) enum Kind {
    /// Мест определения, реализации или использования того, что стоит в месте вопроса.
    Places(Places),
    /// Есть ли определение у слова под указателем при зажатом Ctrl: строка и границы слова.
    Target((usize, usize, usize)),
    /// Вариантов дополнения.
    Complete,
    /// Подсказки о слове под указателем.
    Info(WordSpan),
    /// Параметров вызова у курсора.
    Signature(Call),
    /// Быстрых исправлений у курсора; замечания сервера у курсора - контекст вопроса.
    Fixes(Vec<Problem>),
    /// Достроить исправление без правки.
    Resolve(Box<CodeAction>),
    /// Подсказок в коде этих строк.
    Inlays(Range<usize>),
    /// Структуры файла.
    Symbols,
    /// Шаг иерархии типов; у родителей и наследников - элемент иерархии типа от сервера.
    Hierarchy(Step, Value),
}

/// Слово текста: строка, начало и конец в символах.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WordSpan {
    pub(crate) line: usize,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// Ответ серверов спросившему; варианты заморожены (3.11), в коробке - весь ответ (`Answer`).
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum ServersAnswer {
    /// Спросить некого.
    Refused(Why),
    /// Вопрос о местах ждал, пока сервер готовился: задать заново.
    Deferred,
    /// Места: файлы, строки и позиции в единицах UTF-16 или отказ сервера.
    Places(PlacesQuery, Result<Vec<(PathBuf, usize, usize)>, String>),
    /// Есть ли определение у слова под указателем.
    Target(PathBuf, u64, (usize, usize, usize), bool),
    /// Подсказка о слове.
    Info((PathBuf, u64, WordSpan), Option<Hover>),
    /// Варианты дополнения у места.
    Completed(PathBuf, u64, Option<CompletionResponse>),
    /// Параметры вызова у места.
    Signature((PathBuf, u64, Cursor), Option<SignatureHelp>),
    /// Подсказки в коде строк файла.
    Inlays((PathBuf, u64, Range<usize>), Vec<InlayHint>),
    /// Структура файла.
    Symbols(PathBuf, u64, Option<DocumentSymbolResponse>),
    /// Быстрые исправления у места.
    Fixes(FixesQuery, Vec<CodeActionOrCommand>),
    /// Достроенное исправление.
    Resolved(PathBuf, u64, Option<CodeAction>),
    /// Ответ сервера на шаг иерархии типов.
    Hierarchy(Step, Value),
}

/// Почему спросить некого.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// У языка нет сервера.
    NoServer,
    /// Сервер не готов или на такой вопрос не отвечает.
    NotReady,
    /// Набранный знак не вызывает подсказку параметров.
    NotTrigger,
    /// Сервер не даёт исправлений.
    NoFixes,
    /// Сервер остановлен или вопрос сменился новым.
    Gone,
}

/// Вопрос о местах: файл, номер текста, вид мест и место вопроса.
#[derive(Debug)]
pub(crate) struct PlacesQuery {
    pub(crate) file: PathBuf,
    pub(crate) revision: u64,
    pub(crate) places: Places,
    pub(crate) at: Cursor,
}

/// Вопрос об исправлениях: файл, номер текста и место.
#[derive(Debug)]
pub(crate) struct FixesQuery {
    pub(crate) file: PathBuf,
    pub(crate) revision: u64,
    pub(crate) at: Cursor,
}
