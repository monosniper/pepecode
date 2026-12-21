use std::path::PathBuf;

use pepe_core::Cursor;
use pepe_lib::editor::tabs::{CloseAction, PathForm};

use crate::{exec::Reply, popup::msg::PopupAnswer};

#[derive(Debug)]
pub enum PanesMsg {
    /// Вкладка открытого текста: в панели с фокусом или соседней (`aside`); уже стоящая остаётся
    /// на месте, а с `aside` из панели с фокусом переезжает. Показанная берёт фокус, если не
    /// `stay`.
    PlaceTab {
        path: PathBuf,
        in_other_pane: bool,
        show: bool,
        keep_focus: bool,
        /// Читаемых больше нет: порядок прошлого сеанса больше не нужен.
        restore_done: bool,
    },
    /// Вкладки прошлого сеанса встанут по его порядку, как только откроются их тексты.
    RestoreOrder(TabOrder),
    /// Закрыть вкладки панели с фокусом: какие - относительно показанной.
    Close(CloseAction),
    /// Записать показанное в активной панели.
    SaveShown,
    /// Фокус - левой или правой панели.
    FocusPane { right: bool },
    /// Вкладка своей панели на столько дальше по кругу.
    Cycle(isize),
    /// Показанную вкладку - в левую или правую панель.
    MoveTab { right: bool },
    /// Путь показанной вкладки - в буфер обмена.
    CopyPath(PathForm),
    /// Ответ меню вкладки, чей текст открыт под номером `opened`.
    Picked {
        opened: u64,
        answer: Reply<PopupAnswer>,
    },
    /// Показ сменился: ряды полосы прокручиваются к показанной вкладке.
    Reveal,
}

/// Порядок вкладок прошлого сеанса: ряды панелей, показанное в активной и в другой.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabOrder {
    pub rows: [Vec<PathBuf>; 2],
    pub shown: Option<PathBuf>,
    pub other: Option<PathBuf>,
}

#[derive(Debug)]
pub enum PanesEvent {
    /// Пользователь ушёл с места другой вкладкой или панелью.
    PlaceLeft {
        from: (PathBuf, Cursor),
        /// В нём искали: строка поиска закрывается раньше, чем о событии узнают.
        searching: bool,
    },
}
