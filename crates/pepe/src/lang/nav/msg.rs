//! Сообщения `Nav`: переходы к определению, реализациям и использованиям, ссылка и слово под
//! указателем с Ctrl, подсказка о переходе, иерархия типов и знаки у методов, списки мест.

use std::{borrow::Cow, path::PathBuf};

use lsp_types::{DocumentSymbol, DocumentSymbolResponse, SymbolKind};
use pepe_core::Cursor;

use crate::app::ask::{Message, Ticket};
use crate::lang::syntax::pieces;
use crate::lsp::{self, language_servers::Places, msg::Spot};

/// Сообщение переходам.
#[derive(Debug)]
pub(crate) enum NavMsg {
    /// Места определения, реализации или использования того, что стоит в месте `from`
    /// показанного текста (`None` - у курсора); список нескольких мест - у точки `at`.
    Define {
        method: Places,
        at: Spot,
        from: Option<Cursor>,
    },
    /// Ctrl+B и Ctrl+щелчок: ссылка под курсором - браузеру, пространство имён PHP - дереву,
    /// иначе переход к определению.
    FollowLink,
    /// Щелчок по знаку у метода строки `line` показанного текста; список мест - у точки `at`.
    MarkClick { line: usize, at: Option<(f64, f64)> },
    /// Указатель двинулся или сменились модификаторы: точка окна `at`, место текста под ним
    /// (`pointed`, по карте прошлого кадра); `held` - Ctrl зажат над текстом, ничего не тянут.
    Pointer {
        at: (f64, f64),
        pointed: Option<Cursor>,
        held: bool,
    },
    /// Короткая подсказка о переходе у курсора.
    Tip(Cow<'static, str>),
    /// Структура текста `revision` файла `file` от сервера: его типы с методами.
    Outlined {
        file: PathBuf,
        revision: u64,
        types: Vec<Type>,
    },
    /// Поток "строки мест" прочитал строки кода мест списка `id`; упавший - без строк.
    PlaceLines { id: u64, lines: Vec<PlaceLine> },
    /// Сервер закончил первый скан проекта: знаки у методов всех текстов заново.
    ServersReady,
    /// Старый путь до `Fact::Moved` (Т6б): файл ушёл с этого пути.
    Moved(PathBuf),
    /// Ответ серверов или списка мест.
    Answered(Ticket, crate::app::Answer),
}

impl Message for NavMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(NavMsg::Answered(ticket, answer))
    }
}

/// Тип файла из структуры от сервера: имя, класс ли (иначе интерфейс), место от начала до конца,
/// место имени и методы с местами имён. Места - в единицах UTF-16.
#[derive(Debug, PartialEq)]
pub(crate) struct Type {
    pub(crate) name: String,
    pub(crate) class: bool,
    pub(crate) range: (Cursor, Cursor),
    pub(crate) at: Cursor,
    pub(crate) methods: Vec<(String, Cursor)>,
}

/// Виды частей структуры файла: типы с методами и методы.
const TYPES: [SymbolKind; 2] = [SymbolKind::CLASS, SymbolKind::INTERFACE];
const METHODS: [SymbolKind; 3] = [
    SymbolKind::METHOD,
    SymbolKind::CONSTRUCTOR,
    SymbolKind::FUNCTION,
];

impl Type {
    /// Типы с методами из ответа `result` на `documentSymbol`. Плоский список
    /// (`SymbolInformation`) не подчиняет методы типам: из него типов нет.
    pub(crate) fn all(result: Option<&DocumentSymbolResponse>) -> Vec<Type> {
        let mut found = Vec::new();
        if let Some(DocumentSymbolResponse::Nested(tree)) = result {
            collect(tree, &mut found);
        }

        found
    }

    /// Место имени метода `name`.
    pub(crate) fn method(&self, name: &str) -> Option<Cursor> {
        let (_, at) = self.methods.iter().find(|(known, _)| known == name)?;

        Some(*at)
    }
}

fn collect(symbols: &[DocumentSymbol], found: &mut Vec<Type>) {
    for symbol in symbols {
        let children = symbol.children.as_deref().unwrap_or_default();
        if TYPES.contains(&symbol.kind) {
            let methods = (children.iter())
                .filter(|child| METHODS.contains(&child.kind))
                .map(|method| (bare(&method.name), lsp::point(method.selection_range.start)));
            found.push(Type {
                name: symbol.name.clone(),
                class: symbol.kind == SymbolKind::CLASS,
                range: (lsp::point(symbol.range.start), lsp::point(symbol.range.end)),
                at: lsp::point(symbol.selection_range.start),
                methods: methods.collect(),
            });
        }
        collect(children, found);
    }
}

/// Имя метода без списка параметров: часть серверов называет метод `run(x)`.
fn bare(name: &str) -> String {
    name.split('(').next().unwrap_or_default().trim().to_owned()
}

/// Строка кода места, прочитанная в фоне: номер строки списка, текст без отступа, его место
/// в строке файла, найденное имя и виды места использования.
#[derive(Debug)]
pub(crate) struct PlaceLine {
    pub(crate) row: usize,
    pub(crate) text: String,
    pub(crate) spot: pieces::Spot,
    pub(crate) found: (usize, usize),
    pub(crate) kinds: u8,
}
