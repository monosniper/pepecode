use std::path::PathBuf;

use pepe_core::Cursor;
use pepe_lib::editor::tabs::{CloseAction, PathForm};

use crate::{exec::Reply, popup::msg::Picked};

#[derive(Debug)]
pub enum PanesMsg {
    /// Вкладка открытого текста: в панели клавиш или соседней (`aside`); уже стоящая остаётся
    /// на месте, а с `aside` из панели клавиш переезжает. Показанная берёт клавиши, если не
    /// `stay`.
    Put {
        path: PathBuf,
        aside: bool,
        show: bool,
        stay: bool,
        /// Читаемых больше нет: порядок прошлого сеанса больше не нужен.
        settled: bool,
    },
    /// Вкладки прошлого сеанса встанут по его порядку, как только откроются их тексты.
    Resume(Order),
    /// Закрыть вкладки панели с клавишами: какие - относительно показанной.
    Close(CloseAction),
    /// Записать показанное в активной панели.
    SaveShown,
    /// Клавиши - левой или правой панели.
    Side { right: bool },
    /// Вкладка своей панели на столько дальше по кругу.
    Cycle(isize),
    /// Показанную вкладку - в левую или правую панель.
    Carry { right: bool },
    /// Путь показанной вкладки - в буфер обмена.
    CopyPath(PathForm),
    /// Ответ меню вкладки, чей текст открыт под номером `opened`.
    Picked { opened: u64, answer: Reply<Picked> },
    /// Показ сменился: ряды полосы прокручиваются к показанной вкладке.
    Reveal,
}

/// Порядок вкладок прошлого сеанса: ряды панелей, показанное в активной и в другой.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Order {
    pub rows: [Vec<PathBuf>; 2],
    pub shown: Option<PathBuf>,
    pub other: Option<PathBuf>,
}

#[derive(Debug)]
pub enum PanesEvent {
    /// Пользователь ушёл с места другой вкладкой или панелью.
    Left {
        from: (PathBuf, Cursor),
        /// В нём искали: строка поиска закрывается раньше, чем о событии узнают.
        searching: bool,
    },
}
