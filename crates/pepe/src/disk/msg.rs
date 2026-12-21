use std::{path::PathBuf, sync::Arc};

use pepe_core::{Buffer, Encoding, Snapshot};
use pepe_ui::text::Phrase;

use crate::{
    exec::{QuestionId, Reply, Responder, view::Point, work::Answer},
    popup::msg::Picked,
    status::msg::StatusMsg,
    system::{DiskStamp, Replacement, WatchEvent},
};

#[derive(Debug)]
pub enum DiskMsg {
    /// От слежки.
    Seen(WatchEvent),
    /// Сменилось что угодно (ветка, поставлен git): событие обо всём и сверка открытых.
    Sweep,
    /// Итог сверки текста `revision`.
    Checked {
        path: PathBuf,
        revision: u64,
        answer: Answer<Check>,
    },
    /// Записать; с `over` - и поверх чужих перемен.
    Write {
        snapshot: Snapshot,
        state: u64,
        over: bool,
    },
    Written {
        path: PathBuf,
        revision: u64,
        state: u64,
        answer: Answer<Written>,
    },
    /// Замена в файлах, которые не открыты, по одному; `done` - что уже сделано в текстах.
    Swap {
        files: Vec<PathBuf>,
        swap: Arc<Replacement>,
        done: Tally,
    },
    /// Итог замены в файле.
    Swapped {
        path: PathBuf,
        answer: Answer<Result<usize, String>>,
    },
    /// Итог записи `revision` текстом уже получен.
    Ended {
        path: PathBuf,
        revision: u64,
    },
    /// Прочитано с диска, чтобы взять вместо текста `revision`.
    Taken {
        path: PathBuf,
        revision: u64,
        answer: Answer<Check>,
    },
    /// Нажата кодировка в строке статуса: меню встаёт у точки `at`.
    Encoding {
        at: Point,
    },
    /// Ответ меню кодировки или окошка о ней о тексте `path`.
    Picked {
        path: PathBuf,
        pick: Pick,
        answer: Reply<Picked>,
    },
    /// Прочитано в кодировке, выбранной для текста `revision`.
    Reread {
        path: PathBuf,
        revision: u64,
        answer: Answer<Result<(Buffer, DiskStamp), String>>,
    },
    /// Сверить открытый файл с диском: его записали мимо текста (чат, файл настроек).
    Recheck(PathBuf),
    /// Стенограмму `path` ведёт идущий чат (`live`) или чат кончился: пока он идёт, она с диском
    /// не сверяется - вкладка полнее файла.
    Live {
        path: PathBuf,
        live: bool,
    },
    /// Записать значения в файл настроек (`None` удаляет строки ключа); ответ - новый текст
    /// файла или отказ словами.
    Settings(Settings, Responder<super::Disk>),
    Withdrawn(QuestionId),
}

/// Значения файла настроек `file`.
#[derive(Debug)]
pub struct Settings {
    pub file: PathBuf,
    pub values: Vec<(String, Option<String>)>,
}

/// О чём спрошено меню или окошко кодировки.
#[derive(Clone, Debug)]
pub enum Pick {
    /// Перечитать или сохранить в другой.
    Menu,
    /// Кодировки `list` на выбор: текст перечитывается в выбранной (`reread`) или сохраняется.
    Encodings { reread: bool, list: Vec<Encoding> },
    /// Перечитать текст с правками в `encoding`: правки пропадут.
    Reread(Encoding),
    /// Знака нет в кодировке текста: сохранить ли в UTF-8.
    Unencodable,
}

/// Что на диске против текста и его последней записи.
#[derive(Debug)]
pub enum Check {
    /// Отметка та же, что знает текст.
    Same(Option<DiskStamp>),
    /// Файла нет.
    Gone,
    /// Не узнать, есть ли файл.
    Unknown,
    /// Содержимое - состояние `state` текста `revision`: нынешнего или последнего записанного.
    Ours {
        revision: u64,
        state: u64,
        stamp: DiskStamp,
    },
    /// Чужое.
    Other { buffer: Buffer, stamp: DiskStamp },
    /// Не читается; `error` - почему, если об этом ещё не сказано.
    Unread {
        stamp: DiskStamp,
        error: Option<String>,
    },
}

#[derive(Debug)]
pub enum Written {
    Done(DiskStamp),
    /// Файл изменился на диске: не записан.
    Refused,
    /// Знака нет в кодировке файла: не записан.
    Unencodable(char),
    Failed(String),
}

/// Итог замены по проекту.
#[derive(Debug, Default)]
pub struct Tally {
    /// Сколько мест и в скольких файлах заменено.
    pub count: usize,
    pub files: usize,
    /// Не заменённое: файл и почему.
    pub failed: Vec<String>,
}

impl Tally {
    /// Итог - в строку статуса.
    pub fn said(&self) -> StatusMsg {
        let Tally { count, files, .. } = *self;
        let done = Phrase::Replaced { count, files }.to_string();
        if self.failed.is_empty() {
            return StatusMsg::Done(done);
        }
        let (done, failed) = (&done, &self.failed.join(", "));

        StatusMsg::Fail(Phrase::NotReplaced { done, failed }.to_string())
    }
}

#[derive(Debug)]
pub enum DiskEvent {
    /// Файлы сменились не нами; `moved` - из них те, что появились, пропали или переименованы;
    /// `all` - какие, неизвестно.
    Changed {
        paths: Vec<PathBuf>,
        moved: Vec<PathBuf>,
        all: bool,
    },
    /// Запись файла кончилась; `failure` - отказ словами.
    Written {
        path: PathBuf,
        failure: Option<String>,
    },
    /// Замена по проекту кончилась.
    Swapped,
}
