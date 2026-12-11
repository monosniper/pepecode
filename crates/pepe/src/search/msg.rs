//! Сообщения `Search`: поиск в показанном файле, переход и замена найденного; поиск по проекту,
//! его список, раскраска кусков и замена по файлам.

use std::{path::PathBuf, sync::Arc};

use pepe_core::{Cursor, Flags};
use pepe_ui::keys::Act;

use crate::app::ask::{Message, Ticket};
use crate::editor::pointer::msg::WheelInput;
use crate::lang::syntax::{Colors, Span, pieces::Spot};
use crate::paint::SearchToggle;

/// Сообщение поиску.
#[derive(Debug)]
pub(crate) enum SearchMsg {
    /// Открыть строку поиска `kind`; `replace` - с полем замены.
    Open { kind: SearchKind, replace: bool },
    /// Поток поиска в файле ответил: вхождения поиска `id` в тексте номер `revision` (строка,
    /// начало и конец); упавший поток - пусто.
    Found {
        id: u64,
        revision: u64,
        found: Vec<(usize, usize, usize)>,
    },
    /// К вхождению: ближайшему от курсора (0), следующему (1) или предыдущему (-1), по кругу.
    Jump(isize),
    /// Переключатель поиска сменился: поиск заново.
    Switch(SearchToggle),
    /// Заменить выделенное вхождение и выделить следующее.
    ReplaceOne,
    /// Заменить все вхождения в показанном файле одной правкой.
    ReplaceAll,
    /// Поток поиска по проекту ответил на поиск `id`.
    GrepDone { id: u64, found: SearchResults },
    /// Поток замены по проекту ответил.
    Replaced(ReplaceResult),
    /// Клавиша окошка поиска по проекту: шаг по строкам, открыть выбранную, страница
    /// предпросмотра.
    Line(Act),
    /// Нажатие на строку `row` списка окошка; `shift` - открыть в соседней панели.
    LinePress { row: usize, shift: bool },
    /// Флажок замены у строки списка.
    Check(usize),
    /// Ctrl+нажатие в предпросмотре на месте `at`: показанный файл открывается насовсем.
    Leave { at: Cursor },
    /// Цвета строк файла `path` для кусков его кода в списке.
    Colored { path: PathBuf, colors: Arc<Colors> },
    /// Колесо над списком окошка поиска по проекту.
    WheelGrep(WheelInput),
    /// Поток обхода прочитал файлы проекта `root`, пути от корня; `cut` - обход без git
    /// обрезан; упавший - пусто.
    Files {
        root: PathBuf,
        files: Vec<String>,
        cut: bool,
    },
    /// Поток ранжирования ответил на ранжирование `id`: пути от корня, лучшие первыми.
    Ranked { id: u64, files: Vec<String> },
    /// Ответ строки ввода.
    Answered(Ticket, crate::app::Answer),
}

/// Найденная строка поиска по проекту.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub(crate) path: PathBuf,
    /// Путь от корня проекта.
    pub(crate) name: String,
    pub(crate) line: usize,
    /// Столбец начала найденного в строке файла, в символах.
    pub(crate) column: usize,
    /// Строка без отступа и где в ней найденное: начало и конец в символах.
    pub(crate) text: String,
    pub(crate) found: (usize, usize),
    /// Цвета подсветки синтаксиса строки: участки в байтах от начала `text`.
    pub(crate) colors: Vec<Span>,
    /// Где `text` лежит в строке файла: по нему режутся цвета разбора файла.
    pub(crate) spot: Spot,
}

/// Найденное поиском по проекту: искомое с переключателями, строки, было ли их больше и
/// близкое имя из проекта, если не нашлось ничего.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchResults {
    pub(crate) query: String,
    pub(crate) flags: Flags,
    pub(crate) lines: Arc<[Line]>,
    pub(crate) more: bool,
    pub(crate) guess: Option<String>,
}

/// Правки текста одной командой `Command::Replace`: места и тексты.
pub(crate) type TextEdits = Vec<(Cursor, Cursor, String)>;

/// Итог замены по проекту в фоне.
#[derive(Debug, Default)]
pub struct ReplaceResult {
    /// Правки открытых текстов: файл, номер текста, в котором они найдены, и правки.
    pub(crate) tabs: Vec<(PathBuf, u64, TextEdits)>,
    /// Сколько замен в каждом записанном файле.
    pub(crate) written: Vec<usize>,
    /// Не записанные файлы: путь от корня и ошибка.
    pub(crate) failed: Vec<String>,
}

/// Какой поиск спрашивает строку.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SearchKind {
    /// В показанном файле.
    Find,
    /// По проекту.
    Grep,
    /// Файла по имени.
    File,
}

impl Message for SearchMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(SearchMsg::Answered(ticket, answer))
    }
}
