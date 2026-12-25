use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{Buffer, FileEncoding, IndentationLayer, Snapshot};
use pepe_lib::infra::panics::internal_error;
use pepe_ui::text::{Phrase, UiText, t};

use crate::{
    exec::{QuestionId, Reply, Responder, view::Point, work::Answer},
    popup::msg::PopupAnswer,
    status::msg::StatusMsg,
    system::{FileChange, FileStamp, Replacement, WatchEvent},
};

#[derive(Debug)]
pub enum DiskMsg {
    /// Слежка сообщила об изменениях в каталоге.
    WatchEvent(WatchEvent),
    /// Изменение файла, который недавно писал сам редактор, и нынешняя отметка этого файла (`None` -
    /// файла нет); вместо них `None` - отметка не прочитана.
    RecentWriteChecked(Answer<Option<(FileChange, Option<FileStamp>)>>),
    /// Могло измениться что угодно (сменили ветку, установили git): сообщить об этом и сверить все
    /// открытые файлы.
    CheckEverything,
    /// Git сдвинул HEAD: файлы, которые различаются в прежнем и новом коммите.
    HeadMoved(Vec<FileChange>),
    /// Кончилась сверка текста ревизии `revision` с диском.
    Checked {
        path: PathBuf,
        revision: u64,
        answer: Answer<DiskState>,
    },
    /// Записать снимок текста.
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
    /// Спросить в окне системы, под каким именем записать текст `path`.
    SaveAs(PathBuf),
    /// Файл выбран; `None` - пользователь передумал, ошибка - окно не открылось.
    PlaceChosen(Answer<Result<Option<PathBuf>, String>>),
    /// Записать снимок текста `source` в файл, путь которого стоит в снимке.
    WriteAs {
        source: PathBuf,
        snapshot: Snapshot,
        state: u64,
    },
    WrittenAs {
        source: PathBuf,
        target: PathBuf,
        revision: u64,
        state: u64,
        answer: Answer<SavedAs>,
    },
    /// Заменить в файлах, которые не открыты; `done` - что уже заменено в открытых текстах.
    ReplaceInFiles {
        files: Vec<PathBuf>,
        swap: Arc<Replacement>,
        done: ReplaceSummary,
    },
    /// Замена в файле кончилась.
    FileReplaced {
        path: PathBuf,
        answer: Answer<Result<usize, String>>,
    },
    /// Все получили итог записи ревизии `revision`: файл больше не пишется.
    WriteEnded {
        path: PathBuf,
        revision: u64,
    },
    /// Файл прочитан, чтобы заменить им текст ревизии `revision`.
    Reloaded {
        path: PathBuf,
        revision: u64,
        answer: Answer<DiskState>,
    },
    /// Нажата кодировка в строке статуса: открыть меню у точки `at`.
    Encoding {
        at: Point,
    },
    /// Пришёл ответ меню или окошка о кодировке текста `path`.
    EncodingAnswered {
        path: PathBuf,
        question: EncodingQuestion,
        answer: Reply<PopupAnswer>,
    },
    /// Файл прочитан в кодировке, выбранной для текста ревизии `revision`.
    Reread {
        path: PathBuf,
        revision: u64,
        answer: Answer<Result<RereadFile, String>>,
    },
    /// Сверить открытый файл с диском: его записали не через текст (чат, настройки).
    Recheck(PathBuf),
    /// Чат, который ведёт стенограмму `path`, начался (`live`) или кончился. Пока он идёт, с диском
    /// её не сверяют: во вкладке может быть больше, чем в файле.
    ChatTranscript {
        path: PathBuf,
        live: bool,
    },
    Ask(DiskRequest, Responder<super::Disk>),
    Withdrawn(QuestionId),
}

/// Запись, итога которой ждёт тот, кто о ней просит.
#[derive(Debug)]
pub enum DiskRequest {
    Settings(SettingsWrite),
    ClosedFile(ClosedFileWrite),
}

#[derive(Clone, Debug, PartialEq)]
pub enum DiskReply {
    /// Новый текст файла настроек или описание ошибки.
    Settings(Result<String, String>),
    ClosedFile(WriteResult),
}

/// Запись правленого текста файла, который не открыт.
#[derive(Clone, Debug)]
pub struct ClosedFileWrite {
    pub snapshot: Snapshot,
    /// Отметка прочитанного файла: если на диске уже другая, запись отказывает. `None` - записать
    /// поверх чужих изменений.
    pub read_stamp: Option<FileStamp>,
}

/// Что записать в файл настроек `file`: `None` удаляет строки ключа.
#[derive(Debug)]
pub struct SettingsWrite {
    pub file: PathBuf,
    pub values: Vec<(String, Option<String>)>,
}

/// О чём спрашивает меню или окошко кодировки.
#[derive(Clone, Debug)]
pub enum EncodingQuestion {
    /// Перечитать файл или сохранить его в другой кодировке.
    Menu,
    /// В какой из кодировок `list` перечитать (`reread`) или сохранить текст.
    Encodings {
        reread: bool,
        list: Vec<FileEncoding>,
    },
    /// Перечитать ли текст в этой кодировке: правки пропадут.
    Reread(FileEncoding),
    /// Символа нет в кодировке текста: сохранить ли его в UTF-8.
    Unencodable,
}

/// Что лежит на диске по сравнению с текстом и последней его записью.
#[derive(Debug)]
pub enum DiskState {
    /// Отметка файла та же, что знает текст.
    Same(Option<FileStamp>),
    /// Файла нет.
    Gone,
    /// Не удалось узнать, есть ли файл.
    Unknown,
    /// В файле лежит состояние `state` ревизии `revision` этого текста: нынешнее или последнее
    /// записанное.
    OurContent {
        revision: u64,
        state: u64,
        stamp: FileStamp,
    },
    /// Файл изменён снаружи.
    ForeignContent {
        buffer: Buffer,
        /// Отступ, угаданный по прочитанному.
        detected_indentation: IndentationLayer,
        stamp: FileStamp,
    },
    /// Файл не читается; `error` - причина, если о ней ещё не сообщали.
    Unreadable {
        stamp: FileStamp,
        error: Option<String>,
    },
}

/// Файл, перечитанный в выбранной кодировке.
#[derive(Debug)]
pub struct RereadFile {
    pub buffer: Buffer,
    /// Отступ, угаданный по прочитанному.
    pub detected_indentation: IndentationLayer,
    pub stamp: FileStamp,
}

/// Файл, каким он был, когда о нём спросили; `None` - его не было.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AskedFile(pub Option<FileStamp>);

/// На что пользователь согласился при записи.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Overwrite {
    /// Записать поверх этого файла, хотя он изменён снаружи.
    pub foreign_change: Option<AskedFile>,
    /// Записать поверх файла только для чтения.
    pub read_only: bool,
}

impl Overwrite {
    /// Объединяет два согласия: действует каждое, данное хотя бы в одном, а из двух о чужом
    /// изменении - позднее, `other`.
    pub fn or(self, other: Self) -> Self {
        Overwrite {
            foreign_change: other.foreign_change.or(self.foreign_change),
            read_only: self.read_only || other.read_only,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum WriteResult {
    Done(FileStamp),
    /// Не записан: файл только для чтения. `stamp` - его отметка на диске, `overwrite` - на что
    /// согласились до этой записи.
    ReadOnly {
        stamp: Option<FileStamp>,
        overwrite: Overwrite,
    },
    /// Не записан: файл изменился на диске, и его отметка теперь такая.
    Refused(Option<FileStamp>),
    /// Не записан: символа нет в кодировке файла.
    Unencodable(char),
    Failed(String),
}

/// Чем кончилась запись под новым именем.
#[derive(Debug)]
pub struct SavedAs {
    pub result: WriteResult,
    /// Файла до записи не было.
    pub is_new: bool,
}

/// Итог замены по проекту.
#[derive(Debug, Default)]
pub struct ReplaceSummary {
    /// Сколько мест и в скольких файлах заменено.
    pub count: usize,
    pub files: usize,
    /// Файлы, в которых заменить не удалось, с причиной.
    pub errors: Vec<String>,
    /// Файлов в проекте больше предела обхода: до остальных замена не дошла.
    pub is_truncated: bool,
}

impl ReplaceSummary {
    /// Сообщение об итоге для строки статуса.
    pub fn status_message(&self) -> StatusMsg {
        let ReplaceSummary { count, files, .. } = *self;
        let mut message = Phrase::Replaced { count, files }.to_string();
        if self.is_truncated {
            message = Phrase::ReplaceTruncated(&message).to_string();
        }
        if self.errors.is_empty() {
            return match self.is_truncated {
                true => StatusMsg::Show(message),
                false => StatusMsg::Done(message),
            };
        }
        let (message, failures) = (&message, &self.errors.join(", "));

        StatusMsg::Fail(
            Phrase::NotReplaced {
                done: message,
                failed: failures,
            }
            .to_string(),
        )
    }
}

/// Почему файл не записан.
#[derive(Clone, Debug, PartialEq)]
pub enum SaveFailure {
    ChangedOutside,
    ReadOnly,
    /// Символа нет в кодировке файла.
    Unencodable(char),
    Io(String),
    Panicked,
}

impl SaveFailure {
    /// Текст об ошибке записи файла `path`.
    pub fn text(&self, path: &Path) -> String {
        let path = &path.display();
        match self {
            SaveFailure::ChangedOutside => Phrase::ChangedOutside(path).to_string(),
            SaveFailure::ReadOnly => {
                let error = &t(UiText::FileIsReadOnly).to_lowercase();

                Phrase::NotSaved { path, error }.to_string()
            }
            SaveFailure::Unencodable(character) => {
                Phrase::Unencodable(path, *character).to_string()
            }
            SaveFailure::Io(error) => Phrase::NotSaved { path, error }.to_string(),
            SaveFailure::Panicked => internal_error().into(),
        }
    }
}

#[derive(Debug)]
pub enum DiskEvent {
    /// Файлы изменены снаружи; `created_or_deleted` - те из них, что появились, пропали или
    /// переименованы. `all` - могло измениться всё, и списки пусты.
    Changed {
        paths: Vec<PathBuf>,
        created_or_deleted: Vec<PathBuf>,
        all: bool,
    },
    /// Запись файла кончилась; `failure` - почему она не удалась.
    Written {
        path: PathBuf,
        failure: Option<SaveFailure>,
    },
    /// Текст остался без нового имени: в окне системы передумали, или оно не открылось.
    SaveAsCancelled,
    /// Замена по проекту кончилась.
    ReplaceFinished,
}
