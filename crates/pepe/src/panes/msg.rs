use std::path::PathBuf;

use pepe_core::TextPosition;
use pepe_lib::editor::tabs::{PathForm, TabsToClose};

use crate::{exec::Reply, popup::msg::PopupAnswer};

#[derive(Debug)]
pub enum PanesMsg {
    /// Вкладка открытого текста: в панели с фокусом или соседней (`in_other_pane`); уже стоящая остаётся
    /// на месте, а с `in_other_pane` из панели с фокусом переезжает. Показанная берёт фокус, если не
    /// `keep_focus`.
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
    Close(TabsToClose),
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
    MenuAnswered {
        opened: u64,
        answer: Reply<PopupAnswer>,
    },
    /// Показ сменился: ряды полосы прокручиваются к показанной вкладке.
    Reveal,
}

/// Порядок вкладок прошлого сеанса: ряды панелей, показанное в активной и в другой.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabOrder {
    pub tabs: [Vec<PathBuf>; 2],
    pub shown: Option<PathBuf>,
    pub other: Option<PathBuf>,
}

#[derive(Debug)]
pub enum PanesEvent {
    /// Пользователь ушёл с места другой вкладкой или панелью.
    LocationLeft {
        from: (PathBuf, TextPosition),
        /// В нём искали: строка поиска закрывается раньше, чем о событии узнают.
        searching: bool,
    },
}
