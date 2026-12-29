use std::path::PathBuf;

use pepe_core::TextPosition;
use pepe_lib::editor::{
    split_tree::{PaneId, Side, SplitTree},
    tabs::{PathForm, TabAction, TabsToClose},
};

use super::view::PaneTabs;
use crate::{
    exec::{Reply, view::Point},
    popup::msg::PopupAnswer,
};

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
    /// Вкладок сеанса больше ждать нечего: последняя не открылась.
    RestoreDone,
    /// Расставить вкладки по порядку прошлого сеанса, когда откроются их тексты.
    RestoreOrder(TabOrder),
    /// Закрыть вкладки; какие - считается от показанной в активной панели.
    Close(TabsToClose),
    /// Записать файл активной панели.
    SaveShown,
    /// Записать текст активной панели под новым именем.
    SaveShownAs,
    /// Отдать фокус соседней с активной панели с этой стороны.
    FocusNeighbour(Side),
    /// Отдать фокус панели у точки окна.
    FocusAt(Point),
    /// Показать вкладку активной панели на столько дальше; за последней идёт первая.
    Cycle(isize),
    /// Перенести показанную вкладку в соседнюю панель с этой стороны; если панели там нет, она
    /// появляется.
    MoveTab(Side),
    /// Перенести показанную вкладку в новую панель с этой стороны.
    SplitPane(Side),
    /// Собрать вкладки всех панелей в активной.
    Merge,
    /// Поставить границу перед панелью `pane_after` в точку окна.
    DragDivider { pane_after: PaneId, at: Point },
    /// Разделить место поровну между панелями по обе стороны границы перед этой панелью.
    ResetDivider(PaneId),
    /// Скопировать путь показанной вкладки.
    CopyPath(PathForm),
    /// Ответ меню с пунктами `actions` о вкладке, чей текст открыт под номером `opening_id`.
    MenuAnswered {
        opening_id: u64,
        actions: Vec<TabAction>,
        answer: Reply<PopupAnswer>,
    },
    /// Прокрутить полосу к показанной вкладке: она сменилась.
    Reveal,
    /// Прокрутить полосу активной панели на столько рядов. При нуле полосы приводятся к новым местам
    /// вкладок и размерам панелей.
    ScrollTabs(isize),
}

/// Вкладки прошлого сеанса.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabOrder {
    pub panes: Vec<PaneTabs>,
    /// Дерево разрезов, где номер панели - её номер в `panes`. Без него нынешние панели остаются, а
    /// вкладки встают в первую.
    pub splits: Option<SplitTree>,
    /// Файл, показанный в активной панели.
    pub shown_path: Option<PathBuf>,
}

impl TabOrder {
    pub fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.panes.iter().flat_map(|pane| &pane.tabs)
    }

    pub fn contains(&self, path: &PathBuf) -> bool {
        self.paths().any(|it| it == path)
    }
}

#[derive(Debug)]
pub enum PanesEvent {
    /// Пользователь ушёл с места `from` на другую вкладку или в другую панель.
    LocationLeft {
        from: (PathBuf, TextPosition),
        /// Во время ухода шёл поиск. Строка поиска закроется раньше, чем дойдёт это событие.
        is_searching: bool,
    },
}
