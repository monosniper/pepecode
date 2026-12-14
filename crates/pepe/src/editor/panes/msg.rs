//! Сообщения `Panes`: показ, клавиши, закрытие вкладок, перенос и протяжка вкладок, доля
//! панелей, прокрутка рядов.

use std::path::{Path, PathBuf};

use pepe_ui::keys::Act;

use crate::app::ask::{Asker, Message, Ticket};
use crate::editor::Panes;
use crate::editor::pointer::msg::WheelInput;
use crate::infra::util;
use crate::text::{Text, t};

/// Сообщение раскладке вкладок и панелей.
#[derive(Debug)]
pub(crate) enum PanesMsg {
    /// Пользователь выбрал вкладку: она показывается, клавиши уходят редактору; `record` -
    /// уход с прежней пишется в историю.
    Switch { pick: Pick, record: bool },
    /// Вкладка открытого текста `path`: `aside`, а она в панели клавиш - переезжает в соседнюю;
    /// `show` - показать; `record` - уход с прежней пишется в историю; `settled` - других
    /// открытий не ждут (вкладки прошлого сеанса встали все).
    Put {
        path: PathBuf,
        aside: bool,
        #[expect(dead_code, reason = "вкладка предпросмотра поиска - Т11в")]
        peek: bool,
        show: bool,
        record: bool,
        settled: bool,
    },
    /// Куда идут клавиши.
    Focus(Keys),
    /// Клавиша "панель файлов": спрятанная панель показывается с клавишами у дерева, с клавишами
    /// у дерева - прячется, иначе клавиши - дереву.
    PanelFiles,
    /// Экран настроек закрыл основную область (`true`: клавиши - редактору) или открыл её.
    Cover(bool),
    /// Закрыть вкладки: какие - решает `Panes`, тексты закрывает `Texts`.
    Close(Closing),
    /// Вкладку `path` (`None` - показанную с клавишами) - в другую панель: `to` - в правую
    /// (`Some(true)`) или левую, `None` - в соседнюю; клавиши - редактору.
    MoveTab {
        path: Option<PathBuf>,
        to: Option<bool>,
    },
    /// Граница между панелями ведёт к точке `x` окна.
    PullPanes { x: f64 },
    /// Шаг протяжки нажатой вкладки.
    DragTab(TabDragStep),
    /// Колесо или тачпад над вкладками: ряды своей панели листаются.
    ScrollTabs(WheelInput),
    /// Правая кнопка на вкладке `index` у точки окна `at`: меню вкладки.
    TabMenu { index: usize, at: (f64, f64) },
    /// Путь показанной с клавишами вкладки в виде `form` - в буфер обмена.
    CopyPath(PathForm),
    /// Ответ меню вкладки или `Board` о копии пути.
    Answered(Ticket, crate::app::Answer),
    /// Часть сеанса: вкладки левой (`tab`) и правой (`side`) панели, показанная, показанная в
    /// другой, доля левой.
    Keep { asker: Asker<Panes> },
    /// Раскладка вкладок прошлого сеанса.
    Resume(PanesResume),
}

/// Раскладка вкладок прошлого сеанса: вкладки левой (при одной панели - единственной) и правой
/// панели по порядку, показанная, показанная в другой, доля левой; вкладки встают по ней по
/// мере открытия.
#[derive(Debug)]
pub(crate) struct PanesResume {
    pub(crate) tabs: Vec<PathBuf>,
    pub(crate) sides: Vec<PathBuf>,
    pub(crate) shown: Option<PathBuf>,
    pub(crate) other: Option<PathBuf>,
    pub(crate) share: Option<f32>,
}

/// Какую вкладку показать.
#[derive(Debug)]
pub(crate) enum Pick {
    /// Вкладку файла.
    Path(PathBuf),
    /// Следующую своей панели по кругу (`-1` - предыдущую).
    Cycle(isize),
    /// Показанную другой панели; `Some(right)` - только если она справа (слева).
    Pane(Option<bool>),
}

/// Шаг протяжки вкладки.
#[derive(Debug)]
pub(crate) enum TabDragStep {
    /// Указатель в точке окна `at`; вкладку нажали в `from`, её левый верх был в `spot`.
    Pull {
        at: (f64, f64),
        from: (f64, f64),
        spot: (f32, f32),
    },
    /// Отпущена: бросок в цель.
    Drop,
    /// Отменена: вкладка на месте.
    Cancel,
}

/// Кому клавиши.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keys {
    Editor,
    Tree,
}

/// Какие вкладки закрыть.
#[derive(Debug)]
pub(crate) enum Closing {
    /// Показанную с клавишами.
    Active,
    /// Вкладку файла.
    Tab(PathBuf),
    /// Все вкладки панели с клавишами.
    Pane,
    /// Пункт меню вкладки `path`: вкладки её панели.
    Menu { path: PathBuf, action: CloseAction },
    /// Тот же пункт о показанной с клавишами.
    Shown(CloseAction),
}

/// Какие вкладки панели закрывает пункт меню вкладки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum CloseAction {
    This,
    Others,
    Right,
    All,
}

impl CloseAction {
    /// Закрывает ли пункт меню вкладки `index` вкладку `other`.
    pub(crate) fn closes(self, index: usize, other: usize) -> bool {
        match self {
            Self::This => other == index,
            Self::Others => other != index,
            Self::Right => other > index,
            Self::All => true,
        }
    }
}

/// Вид копируемого пути.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PathForm {
    /// Абсолютный путь.
    Full,
    /// От корня проекта; вне проекта - абсолютный.
    FromRoot,
    /// Имя файла или папки.
    Name,
}

impl PathForm {
    /// Вид пути пункта копирования пути `act`.
    pub(crate) fn of_act(act: Act) -> Option<Self> {
        match act {
            Act::PathCopy => Some(Self::Full),
            Act::PathCopyFromRoot => Some(Self::FromRoot),
            Act::PathCopyName => Some(Self::Name),
            _ => None,
        }
    }

    pub(crate) fn label(self) -> (&'static str, Act) {
        match self {
            Self::Full => (t(Text::CopyPath), Act::PathCopy),
            Self::FromRoot => (t(Text::CopyPathFromRoot), Act::PathCopyFromRoot),
            Self::Name => (t(Text::CopyName), Act::PathCopyName),
        }
    }

    pub(crate) fn of(self, path: &Path, root: &Path) -> String {
        match self {
            Self::Full => path.display().to_string(),
            Self::FromRoot => util::relative(path, root).display().to_string(),
            Self::Name => util::name(path),
        }
    }
}

impl Message for PanesMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(PanesMsg::Answered(ticket, answer))
    }
}
