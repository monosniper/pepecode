use std::{path::PathBuf, sync::Arc};

use pepe_core::{Buffer, FileEncoding, Snapshot};
use pepe_ui::text::Phrase;

use crate::{
    exec::{QuestionId, Reply, Responder, view::Point, work::Answer},
    popup::msg::PopupAnswer,
    status::msg::StatusMsg,
    system::{FileStamp, Replacement, WatchEvent},
};

#[derive(Debug)]
pub enum DiskMsg {
    /// От слежки.
    WatchEvent(WatchEvent),
    /// Сменилось что угодно (ветка, поставлен git): событие обо всём и проверка открытых.
    CheckEverything,
    /// Итог проверки текста `revision`.
    Checked {
        path: PathBuf,
        revision: u64,
        answer: Answer<DiskState>,
    },
    /// Записать.
    Write {
        snapshot: Snapshot,
        state: u64,
        overwrite: Overwrite,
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
    EncodingAnswered {
        path: PathBuf,
        pick: EncodingQuestion,
        answer: Reply<PopupAnswer>,
    },
    /// Прочитано в кодировке, выбранной для текста `revision`.
    Reread {
        path: PathBuf,
        revision: u64,
        answer: Answer<Result<(Buffer, FileStamp), String>>,
    },
    /// Проверить открытый файл на диске: его записали мимо текста (чат, файл настроек).
    Recheck(PathBuf),
    /// Стенограмму `path` ведёт идущий чат (`live`) или чат кончился: пока он идёт, она на диске
    /// не проверяется - вкладка полнее файла.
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
    Encodings {
        reread: bool,
        list: Vec<FileEncoding>,
    },
    /// Перечитать текст с правками в `encoding`: правки пропадут.
    Reread(FileEncoding),
    /// Символа нет в кодировке текста: сохранить ли в UTF-8.
    Unencodable,
}

/// Что на диске против текста и его последней записи.
#[derive(Debug)]
pub enum DiskState {
    /// Отметка та же, что знает текст.
    Same(Option<FileStamp>),
    /// Файла нет.
    Gone,
    /// Не узнать, есть ли файл.
    Unknown,
    /// Содержимое - состояние `state` текста `revision`: нынешнего или последнего записанного.
    OurContent {
        revision: u64,
        state: u64,
        stamp: FileStamp,
    },
    /// Изменение снаружи.
    ForeignContent { buffer: Buffer, stamp: FileStamp },
    /// Не читается; `error` - почему, если об этом ещё не сказано.
    Unreadable {
        stamp: FileStamp,
        error: Option<String>,
    },
}

/// Поверх чего пользователь согласился писать.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Overwrite {
    /// Поверх изменения файла снаружи.
    pub foreign_change: bool,
    /// Поверх файла только для чтения.
    pub read_only: bool,
}

impl Overwrite {
    /// Согласие, данное хотя бы в одном из двух.
    pub fn or(self, other: Self) -> Self {
        Overwrite {
            foreign_change: self.foreign_change || other.foreign_change,
            read_only: self.read_only || other.read_only,
        }
    }
}

#[derive(Debug)]
pub enum WriteResult {
    Done(FileStamp),
    /// Файл только для чтения, на диске у него отметка `stamp`: не записан. `overwrite` - на что
    /// согласились до этой записи.
    ReadOnly {
        stamp: Option<FileStamp>,
        overwrite: Overwrite,
    },
    /// Файл изменился на диске: не записан.
    Refused,
    /// Символа нет в кодировке файла: не записан.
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
    /// Файлы изменены снаружи; `moved` - из них те, что появились, пропали или переименованы;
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
