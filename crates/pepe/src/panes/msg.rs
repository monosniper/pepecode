use std::path::PathBuf;

use pepe_core::TextPosition;
use pepe_lib::editor::tabs::{PathForm, TabsToClose};

use crate::{exec::Reply, popup::msg::PopupAnswer};

#[derive(Debug)]
pub enum PanesMsg {
    /// Поставить вкладку открытого текста в активную панель или в соседнюю (`in_other_pane`). Уже
    /// стоящая вкладка остаётся на месте, но с `in_other_pane` переезжает из активной панели в
    /// соседнюю. С `show` вкладка показывается и берёт фокус, если нет `keep_focus`.
    PlaceTab {
        path: PathBuf,
        in_other_pane: bool,
        show: bool,
        keep_focus: bool,
        /// Все файлы прочитаны, и порядок прошлого сеанса больше не нужен.
        restore_done: bool,
    },
    /// Расставить вкладки по порядку прошлого сеанса, когда откроются их тексты.
    RestoreOrder(TabOrder),
    /// Закрыть вкладки активной панели; какие - считается от показанной.
    Close(TabsToClose),
    /// Записать файл активной панели.
    SaveShown,
    /// Отдать фокус левой или правой панели.
    FocusPane { right: bool },
    /// Показать вкладку активной панели на столько дальше; за последней идёт первая.
    Cycle(isize),
    /// Перенести показанную вкладку в левую или правую панель.
    MoveTab { right: bool },
    /// Скопировать путь показанной вкладки.
    CopyPath(PathForm),
    /// Ответ меню вкладки, чей текст открыт под номером `opened`.
    MenuAnswered {
        opened: u64,
        answer: Reply<PopupAnswer>,
    },
    /// Прокрутить полосу к показанной вкладке: она сменилась.
    Reveal,
}

/// Порядок вкладок прошлого сеанса и показанные файлы: `shown` - в активной панели, `other` - в
/// другой.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabOrder {
    pub tabs: [Vec<PathBuf>; 2],
    pub shown: Option<PathBuf>,
    pub other: Option<PathBuf>,
}

#[derive(Debug)]
pub enum PanesEvent {
    /// Пользователь ушёл с места `from` на другую вкладку или в другую панель.
    LocationLeft {
        from: (PathBuf, TextPosition),
        /// Во время ухода шёл поиск. Строка поиска закроется раньше, чем дойдёт это событие.
        searching: bool,
    },
}
