use std::{collections::HashMap, path::PathBuf, sync::Arc};

use pepe_core::{Buffer, Command, FileEncoding, TextPosition};
use pepe_lib::session::file_view_states::FileViewState;
use pepe_ui::draw::DocBlock;
use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    exec::{view::Point, work::Answer},
    system::{ClipboardRead, FileStamp},
};

pub type Loaded = Result<(Buffer, FileStamp), String>;

/// Место перехода.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JumpTarget {
    pub at: TextPosition,
    /// Выделение от `at` до него, курсор - в нём.
    pub end: Option<TextPosition>,
    /// Строка - в середину экрана; иначе - только если её не видно с запасом.
    pub center: bool,
    /// Колонки - в единицах сервера языка.
    pub utf16: bool,
}

impl From<(usize, usize)> for JumpTarget {
    /// Курсор на (строка, символ), строка - в середину.
    fn from((line, column): (usize, usize)) -> Self {
        JumpTarget {
            at: TextPosition { line, column },
            end: None,
            center: true,
            utf16: false,
        }
    }
}

/// Как показать открытый файл.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OpenParams {
    /// В соседней панели.
    pub in_other_pane: bool,
    /// Показать вкладку.
    pub show: bool,
    /// Клавиши остаются, где были: открыто из списка в панели.
    pub keep_focus: bool,
    /// Только ради предпросмотра: закроется вместе с ним.
    pub for_preview: bool,
    pub cause: JumpCause,
    /// Файла нет - он создаётся с этим текстом.
    pub template: Option<&'static str>,
}

/// Чем вызван переход: по причине история решает, писать ли уход с прежнего места.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum JumpCause {
    /// Пользователь ушёл: файл, место, вкладка.
    #[default]
    Jump,
    /// Шаг по найденному; `first` - первый с тех пор, как искать начали.
    SearchStep { first: bool },
    /// Выбрано найденное.
    SearchResult,
    /// Шаг самой истории, вкладка прошлого сеанса.
    NoHistory,
}

#[derive(Debug)]
pub enum TextsMsg {
    /// Открыть файл, курсор - на место `at`; читаемому - показать его иначе.
    Open {
        path: PathBuf,
        at: Option<JumpTarget>,
        how: OpenParams,
    },
    Loaded {
        path: PathBuf,
        answer: Answer<Loaded>,
    },
    /// Закрыть тексты; о правленых спрашивает `UnsavedChanges`.
    Close { paths: Vec<PathBuf> },
    /// Закрыть вместе с правками.
    CloseDiscarding { paths: Vec<PathBuf> },
    /// Текст с диска вместо текста `revision`.
    Reload {
        path: PathBuf,
        revision: u64,
        buffer: Buffer,
        stamp: Option<FileStamp>,
    },
    /// Записать; с `overwrite` - и поверх изменений снаружи на диске.
    Save {
        paths: Vec<PathBuf>,
        overwrite: bool,
    },
    /// Записать по ответу на вопрос о правках: строку статуса запись не убирает.
    SaveAnswered(Vec<PathBuf>),
    /// Состояние `state` текста `revision` лежит на диске с отметкой `stamp`.
    Saved {
        path: PathBuf,
        revision: u64,
        state: u64,
        stamp: Option<FileStamp>,
    },
    /// Курсор - на место.
    MoveCaret {
        path: PathBuf,
        at: JumpTarget,
        cause: JumpCause,
    },
    /// Команда чужого владельца тексту `revision`; текст уже другой - ничего. `reveal` - область
    /// идёт за курсором.
    Edit {
        path: PathBuf,
        revision: u64,
        command: Command,
        reveal: bool,
    },
    /// Свернуть строки после `head` по `last`, свёрнутые - развернуть; текст не сдвигается.
    Fold {
        path: PathBuf,
        head: usize,
        last: usize,
    },
    /// Писать файл в кодировке `encoding`: текст тот же, правка - до записи.
    SetEncoding {
        path: PathBuf,
        encoding: FileEncoding,
    },
    /// Перенос строк текста с клавишами - противоположный нынешнему.
    Wrap,
    /// Буфер обмена прочитан для первой из ждущих вставок.
    Pasted(ClipboardRead),
    /// Докблоки текста `revision` и что с ними сделать.
    Blocks {
        path: PathBuf,
        revision: u64,
        blocks: Arc<Vec<DocBlock>>,
        change: DocblockChange,
    },
    /// Спасённый после сбоя текст файла: открытому - вместо его текста, остальной открывается.
    Rescued { path: PathBuf, text: String },
    /// Вкладки прошлого сеанса.
    RestoreTabs(SavedTabs),
    /// Дописать в конец: так пишет чат. Курсор, выделение и история правок - на местах.
    Append { path: PathBuf, text: String },
    /// Меню действий текста `path`, нажатого правой кнопкой в точке `at` мимо него.
    Menu { path: PathBuf, at: Point },
    /// Колесо над предпросмотром справа от текста: листает текст, как колесо над ним.
    Scroll {
        path: PathBuf,
        wheel: (MouseScrollDelta, TouchPhase),
    },
    /// Клавиши - тексту, а не его предпросмотру.
    Focus(PathBuf),
}

/// Что сделать с докблоками.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DocblockChange {
    /// Разложить оформленные; после открытия (`start`) - все, кроме блока под курсором.
    Render { start: bool },
    /// Блок с первой строкой: оформленный - текстом, текстовый - оформленным.
    Toggle(usize),
    /// Все блоки исходным текстом; иначе - оформленными: их раскладывает `Render` следом.
    Raw(bool),
}

/// Вкладки прошлого сеанса: ряды панелей, показанное в активной и в другой, доля панелей,
/// кодировки и перенос.
#[derive(Debug, Default)]
pub struct SavedTabs {
    pub tabs: Vec<PathBuf>,
    pub right_tabs: Vec<PathBuf>,
    pub shown: Option<PathBuf>,
    pub shown_in_other: Option<PathBuf>,
    pub share: Option<f32>,
    pub encodings: HashMap<PathBuf, FileEncoding>,
    pub wraps: Vec<(PathBuf, bool)>,
}

/// Чем была команда тексту: о наборе спрашивают дополнение и подсказка параметров.
#[derive(Clone, Debug, PartialEq)]
pub enum CommandKind {
    /// Набрано с клавиатуры.
    Typed(Arc<str>),
    /// Стёрто клавишей.
    Erased,
    /// Прочее: курсор, вставка, отмена, правка чужого владельца.
    Other,
}

impl From<&Command> for CommandKind {
    fn from(command: &Command) -> Self {
        match command {
            Command::Type(text) => CommandKind::Typed(text.as_str().into()),
            Command::Delete(_) => CommandKind::Erased,
            _ => CommandKind::Other,
        }
    }
}

/// Указатель над текстом.
#[derive(Clone, Debug, PartialEq)]
pub struct TextPointer {
    pub path: PathBuf,
    /// Точка окна.
    pub at: Point,
    /// Символ под ней в свободной зоне текста; за концом ряда - граница, как у курсора.
    pub hovered_char: Option<TextPosition>,
    /// Строка отметки замечаний у полосы под ней.
    pub problem_mark: Option<usize>,
}

#[derive(Debug)]
pub enum TextsEvent {
    /// Команда тексту исполнена; отказанная - нет. `is_jump` - курсор на месте перехода: строка
    /// статуса стоит.
    CommandDone {
        path: PathBuf,
        command_kind: CommandKind,
        is_jump: bool,
    },
    /// Текст просят записать.
    Saving,
    /// Указатель сдвинулся над текстом; `None` - ушёл с него.
    PointerMoved(Option<TextPointer>),
    /// Переход к файлу или к месту в нём; `from` - показанное до него место.
    Jumped {
        path: PathBuf,
        from: Option<(PathBuf, TextPosition)>,
        /// Место, к которому просили.
        to: Option<TextPosition>,
        cause: JumpCause,
    },
    /// Текст проекта `root` закрыт; место в нём, если его стоит помнить.
    Closed {
        path: PathBuf,
        view_state: Option<FileViewState>,
        root: PathBuf,
    },
}
