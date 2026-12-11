//! Сообщения `Panes`: показ, клавиши, закрытие вкладок.

use std::path::PathBuf;

use crate::app::ask::{Message, Ticket};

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
    /// Экран настроек закрыл основную область (`true`: клавиши - редактору) или открыл её.
    Cover(bool),
    /// Закрыть вкладки: какие - решает `Panes`, тексты закрывает `Texts`.
    Close(Closing),
    /// Правая кнопка на вкладке `index` у точки окна `at`: меню вкладки.
    TabMenu { index: usize, at: (f64, f64) },
    /// Ответ меню вкладки.
    Answered(Ticket, crate::app::Answer),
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

impl Message for PanesMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(PanesMsg::Answered(ticket, answer))
    }
}
