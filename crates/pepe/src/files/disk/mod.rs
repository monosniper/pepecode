//! Открытые файлы против диска: отметки диска (какими файлы прочитаны и записаны), поток своей
//! записи, сверка с диском (`changes`), вопросы о переменах на диске, кодировки чтения
//! (`encodings`), запись файлов (`save`).

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crate::app::ask::Never;
use crate::files::disk::{changes::DiskChange, save::Stamp};

pub(crate) mod changes;
pub(crate) mod encodings;
pub(crate) mod save;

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
    /// Кодировки вкладок прошлого сеанса: файл читается в ней.
    encodings: HashMap<PathBuf, pepe_core::Encoding>,
    /// Поток, пишущий файлы.
    writer: Option<JoinHandle<()>>,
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

    /// Кодировка, в которой открывается файл `path` вкладки прошлого сеанса; забывается.
    pub(crate) fn resumed_encoding(&mut self, path: &Path) -> Option<pepe_core::Encoding> {
        self.encodings.remove(path)
    }

    /// Кодировки вкладок прошлого сеанса.
    pub(crate) fn resume_encodings(&mut self, encodings: HashMap<PathBuf, pepe_core::Encoding>) {
        self.encodings = encodings;
    }

    /// Выбранная кнопка вопроса о файле; `None` - основная.
    pub(crate) fn answer_at(&self) -> Option<usize> {
        self.answer_at
    }

    /// Выбрана кнопка вопроса о перемене на диске.
    pub(crate) fn answer_on(&mut self, button: Option<usize>) {
        self.answer_at = button;
    }

    /// Вопрос о перемене файла `path` на диске снят.
    pub(crate) fn forget_disk(&mut self, path: &Path) {
        self.asked.remove(path);
    }

    /// Файл `path` изменился на диске: `change`.
    pub(crate) fn disk_changed(&mut self, path: PathBuf, change: DiskChange) {
        self.asked.insert(path, change);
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

    /// Запись файлов идёт в потоке `writer`.
    pub(crate) fn writer(&mut self, writer: JoinHandle<()>) {
        self.writer = Some(writer);
    }

    /// Выход ждёт конца записи.
    pub(crate) fn join_writer(&mut self) {
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

impl crate::app::Component for Disk {
    const PART: crate::app::Part = crate::app::Part::Disk;
    type Msg = crate::app::Silent<Self>;
    type Answer = Never;

    fn handle(&mut self, msg: Self::Msg, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {
        msg.never()
    }

    /// Отметка диска закрытого текста забыта.
    fn on_fact(
        &mut self,
        fact: &crate::app::Fact,
        _: &mut crate::app::Cx,
        _fx: &mut crate::app::Fx<Self>,
    ) {
        if let crate::app::Fact::Closed { path, .. } = fact {
            self.forget(path);
        }
    }

    fn layers(&self) -> crate::app::Layers {
        crate::app::Layers::default()
    }

    fn waits_on(&self, _: crate::app::Part) -> bool {
        false
    }

    fn replay(&self, _: &mut crate::app::Fx<Self>) {}

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        None
    }

    fn on_deadline(&mut self, _: Instant, _: &mut crate::app::Cx, _: &mut crate::app::Fx<Self>) {}

    /// Выбор кнопки вопроса забывается; отметки и поток записи остаются.
    fn reset_after_panic(&mut self) {
        self.answer_at = None;
    }
}
