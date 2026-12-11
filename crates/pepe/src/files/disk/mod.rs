//! Открытые файлы против диска: отметки диска (какими файлы прочитаны и записаны), сверка с
//! диском (`changes`), вопросы о переменах на диске, очередь записей, меню кодировки и знак вне
//! кодировки (`work`), запись файлов (`save`).

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::{Encoding, Snapshot};

use crate::app::Fx;
use crate::app::ask::{Asker, Pending};
use crate::editor::texts::msg::{Doc, TextsMsg};
use crate::files::disk::{changes::DiskChange, msg::Stamp};

pub(crate) mod changes;
pub(crate) mod encodings;
pub(crate) mod msg;
pub(crate) mod save;
pub(crate) mod view;
mod work;

/// Задание очереди записей.
#[derive(Debug)]
enum Task {
    /// Снимки текстов и номера их состояния.
    Files(Vec<(Snapshot, u64)>),
    /// Значения в файл настроек; `None` у спрашивающего - он сброшен, ответа нет.
    Settings(PathBuf, Vec<(String, Option<String>)>, Option<Asker<Disk>>),
}

/// Идущая запись: её ответ ждётся.
#[derive(Debug)]
enum Running {
    Files,
    Settings(Option<Asker<Disk>>),
}

/// Что спрошено у `Popup` по билету.
#[derive(Debug)]
enum Popped {
    /// Меню кодировки текста: перечитать или сохранить.
    Encoding(PathBuf),
    /// Кодировки `list` на выбор: текст перечитывается в выбранной (`reread`) или сохраняется.
    Encodings {
        path: PathBuf,
        reread: bool,
        list: Vec<Encoding>,
    },
    /// Знака нет в кодировке текста: сохранить ли в UTF-8.
    Unencodable(PathBuf),
}

/// Открытые файлы против диска.
#[derive(Debug, Default)]
pub(crate) struct Disk {
    /// Отметки диска об открытых файлах: какими редактор их прочёл или записал.
    stamps: HashMap<PathBuf, Stamp>,
    /// Файлы, которые редактор начал записывать, и когда: их события диска - свои.
    writing: HashMap<PathBuf, Instant>,
    /// Что случилось на диске с файлами вкладок, о чём ещё не спросили.
    asked: HashMap<PathBuf, DiskChange>,
    /// Выбранная кнопка вопроса о файле; `None` - основная.
    answer_at: Option<usize>,
    /// Показанный текст - копия `Shown.path`: вопрос о нём держит клавиши, о нём меню
    /// кодировки.
    shown: Option<PathBuf>,
    /// Открытые тексты - копии `Doc`.
    docs: BTreeMap<PathBuf, Doc>,
    /// Очередь записей: задания ждут конца идущей.
    queue: VecDeque<Task>,
    /// Идущая запись.
    running: Option<Running>,
    /// Меню кодировки и окошки о знаке вне кодировки: что спрошено по билету.
    popped: Pending<Popped>,
    /// Стенограммы идущих чатов (`DiskMsg::Live` от `Talk`).
    live: HashSet<PathBuf>,
}

impl Disk {
    /// Размер файла `path` по отметке диска.
    pub(crate) fn bytes(&self, path: &Path) -> Option<u64> {
        self.stamps.get(path).map(|(_, bytes)| *bytes)
    }

    /// Вкладки файла `path` больше нет: отметка диска и неспрошенное о нём забываются.
    pub(crate) fn forget(&mut self, path: &Path) {
        self.asked.remove(path);
        self.stamps.remove(path);
    }

    /// Выбранная кнопка вопроса о файле; `None` - основная.
    pub(crate) fn answer_at(&self) -> Option<usize> {
        self.answer_at
    }

    /// Выбрана кнопка вопроса о перемене на диске.
    pub(crate) fn answer_on(&mut self, button: Option<usize>) {
        self.answer_at = button;
    }

    /// Вопрос о перемене файла `path` на диске снят: текст правится.
    pub(crate) fn forget_disk(&mut self, path: &Path, fx: &mut Fx<Self>) {
        if self.asked.remove(path).is_some() {
            let (path, hold, by) = (path.to_owned(), false, fx.by());
            fx.to(TextsMsg::Hold { path, hold, by });
        }
    }

    /// Файл `path` изменился на диске: `change`; до ответа текст не правится.
    pub(crate) fn disk_changed(&mut self, path: PathBuf, change: DiskChange, fx: &mut Fx<Self>) {
        if self.asked.insert(path.clone(), change).is_none() {
            let by = fx.by();
            fx.to(TextsMsg::Hold {
                path,
                hold: true,
                by,
            });
        }
    }

    /// Перемена файла `path` на диске, о которой ещё не ответили.
    pub(crate) fn disk(&self, path: &Path) -> Option<DiskChange> {
        self.asked.get(path).copied()
    }

    /// Отметка диска файла `path`.
    pub(crate) fn stamp(&self, path: &Path) -> Option<Stamp> {
        self.stamps.get(path).copied()
    }

    /// Отметка диска файла `path` прочитана или записана; `None` - файла нет, забыть.
    pub(crate) fn set_stamp(&mut self, path: &Path, stamp: Option<Stamp>) {
        match stamp {
            Some(stamp) => self.stamps.insert(path.to_owned(), stamp),
            None => self.stamps.remove(path),
        };
    }

    /// Отметка файла `old` переезжает к `new`.
    pub(crate) fn move_stamp(&mut self, old: &Path, new: PathBuf) {
        if let Some(stamp) = self.stamps.remove(old) {
            self.stamps.insert(new, stamp);
        }
    }

    /// Файл `path` пишется с `now`: его перемену на диске слежка не принимает за чужую.
    pub(crate) fn writing(&mut self, path: PathBuf, now: Instant) {
        self.writing.insert(path, now);
    }

    /// Файлы, записанные редактором меньше `own` назад к `now`.
    pub(crate) fn own_writes(&mut self, now: Instant, own: Duration) -> HashSet<PathBuf> {
        self.writing
            .retain(|_, &mut at| now.duration_since(at) < own);

        self.writing.keys().cloned().collect()
    }
}
