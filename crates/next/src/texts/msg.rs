use std::path::PathBuf;

use pepe_core::{Buffer, Cursor, Encoding};

use crate::{
    exec::work::Answer,
    world::{DiskStamp, Pasted},
};

pub type Loaded = Result<(Buffer, DiskStamp), String>;

/// Место перехода.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    pub at: Cursor,
    /// Выделение от `at` до него, курсор - в нём.
    pub end: Option<Cursor>,
    /// Строка - в середину экрана; иначе - только если её не видно с запасом.
    pub center: bool,
    /// Колонки - в единицах сервера языка.
    pub utf16: bool,
}

impl From<(usize, usize)> for Aim {
    /// Курсор на (строка, символ), строка - в середину.
    fn from((line, column): (usize, usize)) -> Self {
        Aim {
            at: Cursor { line, column },
            end: None,
            center: true,
            utf16: false,
        }
    }
}

/// Как показать открытый файл.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct How {
    /// В соседней панели.
    pub aside: bool,
    /// Показать вкладку.
    pub show: bool,
    /// Только ради предпросмотра: закроется вместе с ним.
    pub peek: bool,
    pub cause: Cause,
}

/// Чем вызван переход: по причине история решает, писать ли уход с прежнего места.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Cause {
    /// Пользователь ушёл: файл, место, вкладка.
    #[default]
    Jump,
    /// Шаг по найденному; `first` - первый с тех пор, как искать начали.
    Found { first: bool },
    /// Выбрано найденное.
    Chosen,
    /// Шаг самой истории, вкладка прошлого сеанса.
    Quiet,
}

#[derive(Debug)]
pub enum TextsMsg {
    /// Открыть файл, курсор - на место `at`; читаемому - показать его иначе.
    Open {
        path: PathBuf,
        at: Option<Aim>,
        how: How,
    },
    Loaded {
        path: PathBuf,
        answer: Answer<Loaded>,
    },
    /// Закрыть тексты; о правленых спрашивает `Guard`.
    Close { paths: Vec<PathBuf> },
    /// Закрыть вместе с правками.
    Drop { paths: Vec<PathBuf> },
    /// Текст с диска вместо текста `revision`.
    Reload {
        path: PathBuf,
        revision: u64,
        buffer: Buffer,
        stamp: Option<DiskStamp>,
    },
    /// Записать; с `over` - и поверх чужих перемен на диске.
    Save { paths: Vec<PathBuf>, over: bool },
    /// Состояние `state` текста `revision` лежит на диске с отметкой `stamp`.
    Saved {
        path: PathBuf,
        revision: u64,
        state: u64,
        stamp: Option<DiskStamp>,
    },
    /// Курсор - на место.
    Go {
        path: PathBuf,
        at: Aim,
        cause: Cause,
    },
    /// Свернуть строки после `head` по `last`, свёрнутые - развернуть; текст не едет.
    Fold {
        path: PathBuf,
        head: usize,
        last: usize,
    },
    /// Писать файл в кодировке `encoding`: текст тот же, правка - до записи.
    Encode { path: PathBuf, encoding: Encoding },
    /// Перенос строк текста с клавишами - противоположный нынешнему.
    Wrap,
    /// Буфер обмена прочитан для первой из ждущих вставок.
    Pasted(Pasted),
}

#[derive(Debug)]
pub enum TextsEvent {
    /// Указатель сдвинулся над местом текста; `None` - ушёл с текста.
    Pointed(Option<(PathBuf, (usize, usize))>),
    /// Переход к файлу или к месту в нём; `from` - показанное до него место.
    Jumped {
        path: PathBuf,
        from: Option<(PathBuf, Cursor)>,
        /// Место, к которому просили.
        to: Option<Cursor>,
        cause: Cause,
    },
}
