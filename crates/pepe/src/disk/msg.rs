use std::{path::PathBuf, sync::Arc};

use pepe_core::{Buffer, Encoding, Snapshot};
use pepe_ui::text::Phrase;

use crate::{
    exec::{QuestionId, Reply, Responder, view::Point, work::Answer},
    popup::msg::PopupAnswer,
    status::msg::StatusMsg,
    system::{DiskStamp, Replacement, WatchEvent},
};

#[derive(Debug)]
pub enum DiskMsg {
    /// От слежки.
    WatchEvent(WatchEvent),
    /// Сменилось что угодно (ветка, поставлен git): событие обо всём и сверка открытых.
    CheckEverything,
    /// Итог сверки текста `revision`.
    Checked {
        path: PathBuf,
        revision: u64,
        answer: Answer<DiskState>,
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
        answer: Answer<WriteResult>,
    },
    /// Замена в файлах, которые не открыты, по одному; `done` - что уже сделано в текстах.
    ReplaceInFiles {
        files: Vec<PathBuf>,
        swap: Arc<Replacement>,
        done: ReplaceSummary,
    },
    /// Итог замены в файле.
    FileReplaced {
        path: PathBuf,
        answer: Answer<Result<usize, String>>,
    },
    /// Итог записи `revision` текстом уже получен.
    WriteEnded {
        path: PathBuf,
        revision: u64,
    },
    /// Прочитано с диска, чтобы взять вместо текста `revision`.
    Reloaded {
        path: PathBuf,
        revision: u64,
        answer: Answer<DiskState>,
    },
    /// Нажата кодировка в строке статуса: меню встаёт у точки `at`.
    Encoding {
        at: Point,
    },
    /// Ответ меню кодировки или окошка о ней о тексте `path`.
    Picked {
        path: PathBuf,
        pick: EncodingQuestion,
        answer: Reply<PopupAnswer>,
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
    ChatTranscript {
        path: PathBuf,
        live: bool,
    },
    /// Записать значения в файл настроек (`None` удаляет строки ключа); ответ - новый текст
    /// файла или отказ словами.
    Settings(SettingsWrite, Responder<super::Disk>),
    Withdrawn(QuestionId),
}

/// Значения файла настроек `file`.
#[derive(Debug)]
pub struct SettingsWrite {
    pub file: PathBuf,
    pub values: Vec<(String, Option<String>)>,
}

/// О чём спрошено меню или окошко кодировки.
#[derive(Clone, Debug)]
pub enum EncodingQuestion {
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
pub enum DiskState {
    /// Отметка та же, что знает текст.
    Same(Option<DiskStamp>),
    /// Файла нет.
    Gone,
    /// Не узнать, есть ли файл.
    Unknown,
    /// Содержимое - состояние `state` текста `revision`: нынешнего или последнего записанного.
    OurContent {
        revision: u64,
        state: u64,
        stamp: DiskStamp,
    },
    /// Чужое.
    ForeignContent { buffer: Buffer, stamp: DiskStamp },
    /// Не читается; `error` - почему, если об этом ещё не сказано.
    Unreadable {
        stamp: DiskStamp,
        error: Option<String>,
    },
}

#[derive(Debug)]
pub enum WriteResult {
    Done(DiskStamp),
    /// Файл изменился на диске: не записан.
    Refused,
    /// Знака нет в кодировке файла: не записан.
    Unencodable(char),
    Failed(String),
}

/// Итог замены по проекту.
#[derive(Debug, Default)]
pub struct ReplaceSummary {
    /// Сколько мест и в скольких файлах заменено.
    pub count: usize,
    pub files: usize,
    /// Не заменённое: файл и почему.
    pub failed: Vec<String>,
}

impl ReplaceSummary {
    /// Итог - в строку статуса.
    pub fn status_message(&self) -> StatusMsg {
        let ReplaceSummary { count, files, .. } = *self;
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
    ReplaceFinished,
}
