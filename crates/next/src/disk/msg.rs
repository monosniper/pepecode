use std::{path::PathBuf, sync::Arc};

use pepe_core::{Buffer, Snapshot};
use pepe_ui::text::Phrase;

use crate::{
    exec::work::Answer,
    status::msg::StatusMsg,
    world::{DiskStamp, Swap, Watched},
};

#[derive(Debug)]
pub enum DiskMsg {
    /// От слежки.
    Seen(Watched),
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
        swap: Arc<Swap>,
        done: Tally,
    },
    /// Итог замены в файле.
    Swapped {
        path: PathBuf,
        answer: Answer<Result<usize, String>>,
    },
    /// Итог записи `revision` текстом уже получен.
    Ended { path: PathBuf, revision: u64 },
    /// Прочитано с диска, чтобы взять вместо текста `revision`.
    Taken {
        path: PathBuf,
        revision: u64,
        answer: Answer<Check>,
    },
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
