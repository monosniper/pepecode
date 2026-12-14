//! Сообщения `Prompt` (строка ввода и списки), его ответы спросившему и данные строк списка.

use std::path::{Path, PathBuf};

use pepe_core::Cursor;
use pepe_ui::keys::{Act, Mods};

use crate::app::ask::{Asker, Message, Ticket};
use crate::editor::pointer::msg::WheelInput;
use crate::search::prompt::Prompt;
use crate::text::{Text, t};

/// Сообщение строке ввода.
#[derive(Debug)]
pub(crate) enum PromptMsg {
    /// Строка вопроса `kind` с текстом `text` (выделено в поле - `select`) вместо открытой:
    /// прежней - её спросившему `Dismissed`. `replace` - поле замены с этим текстом; клавиши -
    /// ему, если оно пустое. `close_on_submit` - Enter закрывает строку (`Typed` - последний).
    Ask {
        kind: PromptKind,
        text: String,
        select: Option<(usize, usize)>,
        replace: Option<String>,
        close_on_submit: bool,
        asker: Asker<Prompt>,
    },
    /// Список строки с билетом `to` по набору номер `seq`: не нынешняя строка или старый набор -
    /// отброшен; выбор - на той же строке по подписи, если набор тот же, иначе на первой, не на
    /// заголовке группы.
    Offer {
        to: Ticket,
        seq: u64,
        hits: Vec<Hit>,
    },
    /// Список `hits` в панели файлов по вопросу без строки; открыта строка со своим списком или
    /// полем в дереве - спросившему сразу `Dismissed`. Выбор строки - `Typed` (список остаётся),
    /// закрытие - `Dismissed`.
    List {
        hits: Vec<Hit>,
        asker: Asker<Prompt>,
    },
    /// Нажатие по строке `row` списка строки по вопросу или списка в панели (`shift` - с
    /// Shift): выбор и Enter.
    HitPress { row: usize, shift: bool },
    /// Клавиша списка в панели (слой `PromptList`): шаг по строкам, Enter - выбранная.
    Hit(Act),
    /// Список в панели закрыт: на его месте дерево, клавиши - редактору; спросившему -
    /// `Dismissed`.
    CloseListing,
    /// Колесо над списком окошка или панели.
    WheelHits(WheelInput),
    /// Строка вопроса `Ticket` закрыта спросившим без ответа.
    Close(Ticket),
    /// Набранное строки вопроса `Ticket` - спросившему, как по Enter.
    Submit(Ticket),
    /// Открытая строка закрыта: спросившему - `Dismissed`.
    Dismiss,
    /// Нажатие мимо строки и её списков: строка имени в дереве, окошки поиска по проекту, файла
    /// и веток закрыты (спросившему - `Dismissed`), строка поиска в файле и строки на месте
    /// строки статуса остаются.
    Outside,
    /// Нажатие `clicks`-е подряд в поле `id` открытой строки в символе `at` (`extend` - с
    /// Shift): курсор, слово, всё; клавиши - полю.
    FieldPress {
        id: usize,
        at: usize,
        clicks: usize,
        extend: bool,
    },
    /// Протяжка выделения в поле `id` до символа `at`.
    FieldPull { id: usize, at: usize },
    /// Нажатие у поля открытой строки (слой `Prompt`).
    Key(PromptKey),
    /// Клавиши - полю открытой строки поиска в файле (`field`) или тексту под ней.
    KeysTo { field: bool },
    /// Поле замены строки поиска открыто или закрыто; спросившему - `Typing` с `with`.
    ToggleReplace,
    /// Ответ `Board`: копия или вставка в поле строки.
    Answered(Ticket, crate::app::Answer),
}

/// Нажатие у поля строки ввода: действие раскладки в контексте строки, набранный текст,
/// автоповтор, модификаторы.
#[derive(Debug)]
pub(crate) struct PromptKey {
    pub(crate) act: Option<Act>,
    pub(crate) text: Option<String>,
    pub(crate) repeat: bool,
    pub(crate) mods: Mods,
}

impl Message for PromptMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(PromptMsg::Answered(ticket, answer))
    }
}

/// Ответ строки ввода спросившему по `Asker<Prompt>`.
#[derive(Debug)]
pub(crate) enum PromptAnswer {
    /// Enter (`back` - с Shift); `picked` - выбранная строка списка, `entered` - в каком поле и
    /// каким сочетанием.
    Typed {
        text: String,
        picked: Option<Hit>,
        back: bool,
        entered: Entered,
    },
    /// Набранное: поле и поле замены (`None` - закрыто); `seq` - номер набора строки.
    Typing {
        text: String,
        with: Option<String>,
        seq: u64,
    },
    /// Строка закрыта без ответа.
    Dismissed,
}

/// Чем отдано набранное: Enter в поле строки, Alt+Enter в поле поиска в файле, Enter или
/// Alt+Enter в поле замены.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Entered {
    Field,
    All,
    Replace,
}

/// О чём спрашивает строка ввода.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PromptKind {
    /// Поиск в показанном файле.
    Find,
    /// Поиск по файлам проекта.
    Grep,
    /// Открытие файла проекта по части имени.
    File,
    /// Имя нового файла или каталога.
    Create,
    /// Новое имя файла или каталога.
    Rename,
    /// Ветка из origin для быстрого просмотра.
    Branch,
    /// Ветка, на которую переключается проект: локальная либо из origin.
    Checkout,
    /// Ссылка на merge request или pull request.
    Review,
    /// Сообщение Claude.
    Chat,
    /// Узел GitLab: значение настройки с экрана настроек.
    Gitlab,
}

impl PromptKind {
    /// Подпись строки ввода в строке статуса или заголовок её окошка.
    pub(crate) fn label(self) -> &'static str {
        match self {
            PromptKind::Find => t(Text::AskFind),
            PromptKind::Grep => t(Text::AskGrep),
            PromptKind::File => t(Text::AskFile),
            PromptKind::Branch => t(Text::AskBranch),
            PromptKind::Checkout => t(Text::AskCheckout),
            PromptKind::Review => t(Text::AskReview),
            PromptKind::Chat => "Claude",
            PromptKind::Gitlab => t(Text::AskGitlab),
            PromptKind::Create | PromptKind::Rename => t(Text::Name),
        }
    }
}

/// Строка списка: подпись и то, к чему она ведёт.
#[derive(Debug, Clone)]
pub struct Hit {
    pub(crate) label: String,
    pub(crate) aim: RowTarget,
    /// Номера символов набранного в имени: считаются, когда список предложен.
    pub(crate) letters: Vec<usize>,
}

/// К чему ведёт строка списка.
#[derive(Debug, Clone)]
pub enum RowTarget {
    /// Файл и место в нём, на которое встаёт курсор.
    File {
        path: PathBuf,
        place: Option<Cursor>,
    },
    /// Ветка; `remote` - есть только в origin.
    Branch { name: String, remote: bool },
    /// Заголовок группы: не выбирается.
    Title,
}

impl Hit {
    /// Строка о файле `path`, с местом `place` в нём.
    pub(crate) fn file(label: String, path: PathBuf, place: Option<Cursor>) -> Self {
        Self {
            label,
            aim: RowTarget::File { path, place },
            letters: Vec::new(),
        }
    }

    /// Имя файла строки в окошке поиска файла и каталог, где он лежит (у файла в корне -
    /// `root_name`).
    pub(crate) fn parts<'a>(&'a self, root_name: &'a str) -> (&'a str, &'a str) {
        let (dir, name) = (self.label.rsplit_once('/')).unwrap_or(("", &self.label));

        (name, if dir.is_empty() { root_name } else { dir })
    }

    /// Файл, к которому ведёт строка, если она о файле.
    pub(crate) fn path(&self) -> Option<&Path> {
        match &self.aim {
            RowTarget::File { path, .. } => Some(path),
            _ => None,
        }
    }
}
