use std::{collections::HashMap, path::PathBuf, sync::Arc};

use pepe_core::{
    Buffer, Command, EditHistory, FileEncoding, IndentationLayer, TextPosition, WrappedLines,
};
use pepe_lib::session::file_view_states::FileViewState;
use pepe_ui::draw::DocBlock;
use winit::event::{MouseScrollDelta, TouchPhase};

use crate::{
    disk::msg::Overwrite,
    exec::{view::Point, work::Answer},
    panes::msg::TabOrder,
    symbol_rename::msg::RestoreRequest,
    system::{ClipboardRead, FileStamp},
};

pub type Loaded = Result<LoadedFile, String>;

/// Прочитанный файл и что известно о его отступе.
#[derive(Debug)]
pub struct LoadedFile {
    pub buffer: Buffer,
    /// `None` - файла нет или он не прочитан.
    pub stamp: Option<FileStamp>,
    pub indentation: FileIndentation,
}

/// Отступ файла из источников, которые читаются вместе с ним: `.editorconfig` важнее настроек, а
/// угаданный по тексту действует, когда молчат и они.
#[derive(Clone, Copy, Debug, Default)]
pub struct FileIndentation {
    pub editorconfig: IndentationLayer,
    pub detected_indentation: IndentationLayer,
}

/// Место перехода.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JumpTarget {
    pub at: TextPosition,
    /// Конец выделения от `at`; курсор встаёт в него.
    pub end: Option<TextPosition>,
    /// Показать строку в середине экрана; иначе прокрутка нужна, только если строка не видна с
    /// запасом.
    pub center: bool,
    /// Столбцы посчитаны в единицах UTF-16, как у сервера языка.
    pub utf16: bool,
}

impl From<(usize, usize)> for JumpTarget {
    /// Курсор на строке `line` и символе `column`, строка - в середине экрана.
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
    /// Открыть в соседней панели.
    pub in_other_pane: bool,
    /// Показать вкладку.
    pub show: bool,
    /// Не переносить клавиши в редактор: файл открыт из списка в панели.
    pub keep_focus: bool,
    /// Файл открыт только ради предпросмотра и закроется вместе с ним.
    pub for_preview: bool,
    pub cause: JumpCause,
    /// Текст нового файла: если файла нет, он создаётся с ним.
    pub template: Option<&'static str>,
}

/// Чем вызван переход. От этого зависит, запомнит ли история место, с которого ушли.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum JumpCause {
    /// Пользователь ушёл сам: к файлу, к месту или на другую вкладку.
    #[default]
    Jump,
    /// Шаг по найденному; `is_first` - первый с начала поиска.
    SearchStep { is_first: bool },
    /// Пользователь выбрал одно из найденных мест.
    SearchResult,
    /// Переход не для истории: её собственный шаг, вкладка прошлого сеанса.
    NoHistory,
}

#[derive(Debug)]
pub enum TextsMsg {
    /// Правка текста ревизии `revision`, часть общей: её отменяют и возвращают вместе с правками
    /// других файлов, и просьбу об этом получает `SymbolRename`.
    EditTogether {
        path: PathBuf,
        revision: u64,
        command: Command,
        group: u64,
    },
    /// Отменить или вернуть в этом тексте его часть общей правки.
    UndoTogether(RestoreRequest),
    /// Открыть файл и поставить курсор на место `at`. Если файл уже читается, меняется только то,
    /// как его показать.
    Open {
        path: PathBuf,
        at: Option<JumpTarget>,
        params: OpenParams,
    },
    /// Открыть вкладку без файла; `folder` - директория окна сохранения, без неё - директория
    /// проекта.
    New { folder: Option<PathBuf> },
    Loaded {
        path: PathBuf,
        answer: Answer<Loaded>,
    },
    /// Отступы открытых файлов прочитаны из `.editorconfig` заново.
    EditorconfigRead(Answer<Vec<(PathBuf, IndentationLayer)>>),
    /// Закрыть тексты; о правленых спрашивает `UnsavedChanges`.
    Close { paths: Vec<PathBuf> },
    /// Закрыть вместе с правками.
    CloseDiscarding { paths: Vec<PathBuf> },
    /// Заменить текст прочитанным с диска, если его ревизия всё ещё `revision`.
    Reload {
        path: PathBuf,
        revision: u64,
        buffer: Buffer,
        /// Отступ, угаданный по прочитанному.
        detected_indentation: IndentationLayer,
        stamp: Option<FileStamp>,
    },
    /// Записать тексты на диск.
    Save {
        paths: Vec<PathBuf>,
        overwrite: Overwrite,
    },
    /// Записать текст под именем, которое выберут в окне системы.
    SaveAs(PathBuf),
    /// Файл выбран: отправить текст `source` на запись в `target`.
    WriteAs { source: PathBuf, target: PathBuf },
    /// Состояние `state` текста `source` записано в файл `target`: теперь вкладка - этот файл.
    SavedAs {
        source: PathBuf,
        target: PathBuf,
        revision: u64,
        state: u64,
        stamp: FileStamp,
    },
    /// Записать по ответу на вопрос о правках. Сообщение в строке статуса при этом остаётся.
    SaveAnswered(Vec<PathBuf>),
    /// Записать текст, который форматировали перед записью.
    SaveFormatted { path: PathBuf, overwrite: Overwrite },
    /// Состояние `state` записано на диск: текст был ревизии `revision`, у файла отметка `stamp`.
    Saved {
        path: PathBuf,
        revision: u64,
        state: u64,
        stamp: Option<FileStamp>,
    },
    /// Поставить курсор на место `at`.
    MoveCaret {
        path: PathBuf,
        at: JumpTarget,
        cause: JumpCause,
    },
    /// Выполнить команду другого компонента, если ревизия текста всё ещё `revision`. `reveal` -
    /// прокрутить к курсору.
    Edit {
        path: PathBuf,
        revision: u64,
        command: Command,
        reveal: bool,
    },
    /// Свернуть строки после `head` по `last`, а свёрнутые развернуть. Прокрутка не меняется.
    Fold {
        path: PathBuf,
        head: usize,
        last: usize,
    },
    /// Писать файл в кодировке `encoding`. Текст тот же, но до записи считается правленым.
    SetEncoding {
        path: PathBuf,
        encoding: FileEncoding,
    },
    /// Переключить перенос строк у текста с курсором.
    Wrap,
    /// Посчитан перенос всех строк текста; `None` - работу бросили.
    Wrapped {
        path: PathBuf,
        answer: Answer<Option<WrappedLines>>,
    },
    /// Прочитан буфер обмена для первой из ждущих вставок.
    Pasted(ClipboardRead),
    /// Изменить вид докблоков `blocks`, найденных в тексте ревизии `revision`.
    Blocks {
        path: PathBuf,
        revision: u64,
        blocks: Arc<Vec<DocBlock>>,
        change: DocblockChange,
    },
    /// Вернуть спасённый после сбоя текст: в открытом файле он заменит текст, а закрытый откроется
    /// с ним.
    Rescued { path: PathBuf, text: RescuedText },
    /// Открыть вкладки прошлого сеанса.
    RestoreTabs(SavedTabs),
    /// Дописать в конец файла чата. Курсоры, выделения и история правок не меняются.
    Append { path: PathBuf, text: String },
    /// Открыть меню действий текста `path`: правую кнопку нажали в точке `at` рядом с ним.
    Menu { path: PathBuf, at: Point },
    /// Прокрутить текст колесом, которое крутили над предпросмотром справа от него.
    Scroll {
        path: PathBuf,
        wheel: (MouseScrollDelta, TouchPhase),
    },
    /// Вернуть клавиши от предпросмотра тексту.
    Focus(PathBuf),
}

/// Спасённый текст; история правок есть у безымянного.
#[derive(Clone, Debug)]
pub struct RescuedText {
    pub text: String,
    pub history: Option<EditHistory>,
}

/// Что сделать с докблоками.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DocblockChange {
    /// Показать оформленными. После открытия (`start`) - все, кроме блока под курсором, а потом
    /// только те, что уже оформлены.
    Render { start: bool },
    /// Переключить вид блока, который начинается с этой строки.
    Toggle(usize),
    /// `true` - показать все блоки исходным текстом, `false` - разрешить оформленные: их разложит
    /// следующий `Render`.
    Raw(bool),
}

/// Вкладки прошлого сеанса, кодировки и перенос строк их файлов.
#[derive(Debug, Default)]
pub struct SavedTabs {
    pub tabs: TabOrder,
    pub encodings: HashMap<PathBuf, FileEncoding>,
    pub wraps: Vec<(PathBuf, bool)>,
}

/// Какой была команда тексту: после набора дополнение и подсказка параметров решают, показаться ли.
#[derive(Clone, Debug, PartialEq)]
pub enum CommandKind {
    /// Набрано с клавиатуры.
    Typed(Arc<str>),
    /// Стёрто клавишей.
    Erased,
    /// Остальное: движение курсора, вставка, отмена, правка другого компонента.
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
    /// Точка в окне.
    pub at: Point,
    /// Символ под указателем; за концом ряда - граница, как у курсора.
    pub hovered_char: Option<TextPosition>,
    /// Строка замечания, чья отметка на полосе прокрутки под указателем.
    pub problem_mark: Option<usize>,
}

#[derive(Debug)]
pub enum TextsEvent {
    /// Команда тексту исполнена; об отказанной события нет. `is_jump` - команда поставила курсор на
    /// место перехода, и строка статуса не меняется.
    CommandDone {
        path: PathBuf,
        command_kind: CommandKind,
        is_jump: bool,
    },
    /// Текст попросили записать.
    Saving,
    /// Текст записан на диск.
    Saved { path: PathBuf },
    /// Указатель сдвинулся над текстом; `None` - ушёл с него.
    PointerMoved(Option<TextPointer>),
    /// Перешли к файлу или к месту в нём; `from` - место, показанное до перехода.
    Jumped {
        path: PathBuf,
        from: Option<(PathBuf, TextPosition)>,
        /// Место, к которому просили перейти.
        to: Option<TextPosition>,
        cause: JumpCause,
    },
    /// Закрыт текст из проекта `root`; `view_state` - место в нём, если его стоит помнить.
    Closed {
        path: PathBuf,
        view_state: Option<FileViewState>,
        root: PathBuf,
    },
    /// Текст `old` записан под именем `new` и дальше живёт под ним. Прежний файл, если он был,
    /// остался.
    SavedAs { old: PathBuf, new: PathBuf },
    /// Спасённый после сбоя текст стоит во вкладке `path`.
    Rescued { path: PathBuf },
}
