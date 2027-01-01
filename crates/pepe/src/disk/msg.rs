use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use pepe_core::{Buffer, FileEncoding, IndentationLayer, Snapshot, visible_path};
pub use pepe_lib::config::settings::SettingsWrite;
use pepe_lib::infra::failure::Failure;
use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, shown},
};

use crate::{
    exec::{ComponentId, QuestionId, Reply, Responder, view::Point, work::Answer},
    popup::msg::PopupAnswer,
    status::msg::{Notice, Origin},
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
    /// Файлы, которые git мог переписать: различия прежнего и нового HEAD или рабочей копии после
    /// команды.
    GitChanged(Vec<FileChange>),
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
    PlaceChosen(Answer<Result<Option<PathBuf>, Failure>>),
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
        answer: Answer<Result<usize, Failure>>,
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
        answer: Answer<Result<RereadFile, Failure>>,
    },
    /// Сверить открытый файл с диском: его записали не через текст (файл настроек).
    Recheck(PathBuf),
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
    Settings(Result<String, Failure>),
    ClosedFile(WriteResult),
}

/// Запись правленого текста файла, который не открыт.
#[derive(Clone, Debug)]
pub struct ClosedFileWrite {
    pub snapshot: Snapshot,
    /// Файл, каким его прочитали: если на диске уже другой, запись отказывает.
    pub read_file: AskedFile,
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
        error: Option<Failure>,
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
    Failed(Failure),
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
    pub errors: Vec<Failure>,
    /// Файлов в проекте больше предела обхода: до остальных замена не дошла.
    pub is_truncated: bool,
}

impl ReplaceSummary {
    /// Сообщение об итоге.
    pub fn notice(&self, component: ComponentId) -> Notice {
        let origin = Origin::new(component, UiText::WorkReplacing);
        let ReplaceSummary { count, files, .. } = *self;
        let replaced = Phrase::Replaced { count, files };
        let message = match self.is_truncated {
            true => Phrase::ReplaceTruncated(replaced.into()),
            false => replaced,
        };
        if self.errors.is_empty() {
            let tone = match self.is_truncated {
                true => Tone::Plain,
                false => Tone::Done,
            };

            return Notice::new(origin, tone, message);
        }
        let done = message.into();
        let text = |failures| Phrase::NotReplaced { done, failures };

        Notice::failure(origin, Failure::joined(&self.errors, text))
    }
}

/// Почему файл не записан.
#[derive(Clone, Debug, PartialEq)]
pub enum SaveFailure {
    ChangedOutside,
    ReadOnly,
    /// Символа нет в кодировке файла.
    Unencodable(char),
    Io(Failure),
    Panicked,
}

impl SaveFailure {
    /// Неудача записи файла `path`.
    pub fn of(&self, path: &Path) -> Failure {
        let path = shown(visible_path(path));
        match self {
            SaveFailure::ChangedOutside => Phrase::ChangedOutside(path).into(),
            SaveFailure::ReadOnly => Failure::from(UiText::ReadOnlyFile).of(Phrase::NotSaved(path)),
            SaveFailure::Unencodable(character) => Phrase::Unencodable(path, *character).into(),
            SaveFailure::Io(failure) => failure.clone().of(Phrase::NotSaved(path)),
            SaveFailure::Panicked => UiText::InternalError.into(),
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
    /// События о файлах потеряны: что изменилось, неизвестно. Следом идёт `Changed` с `all`.
    EventsLost,
    /// Запись файла кончилась; `failure` - почему она не удалась.
    Written {
        path: PathBuf,
        failure: Option<SaveFailure>,
    },
    /// Текст остался без нового имени: в окне системы передумали, оно не открылось, или файл не
    /// записался.
    SaveAsCancelled,
    /// Замена по проекту кончилась.
    ReplaceFinished,
}
