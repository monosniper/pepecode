//! Сообщения `Disk`: отметки диска открытых файлов, очередь записей (тексты и файл настроек),
//! вопрос о перемене на диске и перечитывание, меню кодировки; ответ записи настроек.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use pepe_core::{Buffer, Snapshot};
use pepe_ui::keys::Act;

use crate::app::ask::{Asker, Message, Ticket};
use crate::files::disk::Disk;

/// Время правки и размер файла на диске: по ним видно, что файл изменился вне редактора.
pub(crate) type Stamp = (Option<SystemTime>, u64);

/// Отметка файла `path` на диске; `None` - файла нет или он не читается.
pub(crate) fn stamp(path: &Path) -> Option<Stamp> {
    let file = fs::metadata(path).ok()?;

    Some((file.modified().ok(), file.len()))
}

/// Сообщение открытым файлам против диска.
#[derive(Debug)]
pub(crate) enum DiskMsg {
    /// Перемены путей на диске от слежки; `lost` - часть событий потеряна, сверяется всё.
    Changes {
        changes: Vec<crate::platform::Change>,
        lost: bool,
    },
    /// Ответ потока сверки: итог сверки файла `path` с номером текста `revision` при запуске.
    Checked {
        path: PathBuf,
        revision: u64,
        outcome: DiskCheck,
    },
    /// Отметка диска файла `path`: снятая до его чтения или после своей записи; `None` - файла
    /// нет.
    Stamp { path: PathBuf, stamp: Option<Stamp> },
    /// Записать снимки текстов (с номером состояния каждого) заданием очереди записей.
    Write { jobs: Vec<(Snapshot, u64)> },
    /// Ответ потока записи текстов: по каждому файлу записанное состояние либо отказ.
    Written(Vec<(PathBuf, Result<u64, SaveError>)>),
    /// Записать значения в файл настроек `file` заданием очереди (`None` удаляет строки ключа);
    /// ответ `SettingsWritten` по `asker`.
    WriteSettings {
        file: PathBuf,
        values: Vec<(String, Option<String>)>,
        asker: Asker<Disk>,
    },
    /// Ответ потока записи настроек: новый текст файла или ошибка.
    SettingsDone(Result<String, String>),
    /// Окно закрывается (потоки дождались): задания очереди, которые не начались, пишутся сразу.
    Flush,
    /// Нажата кодировка в строке статуса: меню "перечитать в / сохранить в".
    EncodingMenu,
    /// Клавиша при вопросе о файле показанного текста (слой `Question`).
    QuestionKey(Act),
    /// Нажата кнопка `usize` вопроса о файле показанного текста.
    Answer(usize),
    /// Ответ потока перечитывания: текст файла `path` и его отметка диска либо отказ; `revision` -
    /// номер текста при запуске, `force` - текст заменяется и после правок (ответ на вопрос).
    Read {
        path: PathBuf,
        revision: u64,
        read: Result<(Buffer, Option<Stamp>), String>,
        force: bool,
    },
    /// Ответ меню кодировки или окошка о знаке вне кодировки.
    Answered(Ticket, crate::app::Answer),
    /// Файл `path` изменил чат или запись настроек: его текст сверяется с диском.
    Recheck(PathBuf),
    /// Стенограмму `path` ведёт идущий чат (`live`) или чат кончился: пока он идёт, она с диском
    /// не сверяется - вкладка полнее файла.
    Live { path: PathBuf, live: bool },
}

impl Message for DiskMsg {
    fn answered(ticket: Ticket, answer: crate::app::Answer) -> Option<Self> {
        Some(DiskMsg::Answered(ticket, answer))
    }
}

/// Ответ `Disk` спросившему по `Asker<Disk>`.
#[derive(Debug)]
pub(crate) enum DiskAnswer {
    /// Файл настроек записан: его новый текст, или ошибка.
    SettingsWritten(Result<String, String>),
}

/// Почему файл не записан.
#[derive(Debug, PartialEq)]
pub(crate) enum SaveError {
    /// Файл на диске изменён вне редактора: запись затёрла бы чужое.
    Changed,
    /// Знака нет в кодировке файла: запись потеряла бы его.
    Unencodable(char),
    Failed(String),
}

/// Пачка событий диска, разобранная для редактора.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct DiskEventBatch {
    /// Пути без временных файлов записи и копий проверок: их вкладки сверяются с диском.
    pub(crate) tabs: Vec<PathBuf>,
    /// Из них изменённые не своей записью: для поиска, проверок и дерева.
    pub(crate) foreign: Vec<PathBuf>,
    /// Из чужих - те, что появились, пропали или переименованы: их каталоги перечитываются.
    pub(crate) moved: Vec<PathBuf>,
    /// Область изменённых файлов могла смениться: файл появился или пропал, изменился git.
    pub(crate) scope: bool,
}

impl DiskEventBatch {
    /// Перемены коснулись самого git (не своей записью): всё, что знает git, устарело.
    pub(crate) fn git(&self) -> bool {
        (self.foreign.iter()).any(|path| path.components().any(|part| part.as_os_str() == ".git"))
    }
}

/// Итог сверки файла текста с диском.
#[derive(Debug)]
pub(crate) enum DiskCheck {
    Gone,
    /// Изменён: что вышло с новым текстом и отметка диска.
    Changed(ReloadedText, Option<Stamp>),
}

/// Новый текст изменённого файла.
#[derive(Debug)]
pub(crate) enum ReloadedText {
    Text(Buffer),
    /// Не читался: в тексте были правки.
    Skipped,
    /// Не прочитался: текст ошибки.
    Failed(String),
}
