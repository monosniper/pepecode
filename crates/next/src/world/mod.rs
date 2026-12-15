//! Край: часы, файлы и слежка, процессы серверов языка, мерка шрифта.

use std::{
    io,
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};

use pepe_core::{Buffer, Encoding, Snapshot};

use crate::exec::work::{Feed, Later, RequestId, SubId};

/// Язык, для которого есть модуль; в каком языке путь, говорит `config`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Language {
    Rust,
    Python,
}

/// Ответ сервера языка; `None` - сказать нечего.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerReply(pub Option<String>);

/// Что прислал процесс сервера сам.
#[derive(Debug)]
pub enum ServerSignal {
    /// Замечания к тексту `revision`: строка и текст.
    Problems {
        path: PathBuf,
        revision: u64,
        lines: Vec<(usize, String)>,
    },
    /// Процесс кончился.
    Lost,
}

/// Время правки и размер файла: по ним видно, что он изменился.
pub type DiskStamp = (Option<SystemTime>, u64);

/// Мерка моноширинного текста.
#[derive(Clone, Copy, Debug)]
pub struct Fonts {
    pub cell: f64,
    pub line: f64,
}

/// Уведомление серверу языка.
#[derive(Debug)]
pub enum Note {
    Open(Snapshot),
    Change(Snapshot),
    Close(PathBuf),
}

pub trait World: Send + Sync {
    fn now(&self) -> Instant;
    fn fonts(&self) -> &Fonts;

    fn stamp(&self, path: &Path) -> Option<DiskStamp>;
    /// Текст файла в кодировке `wanted`, если байты в ней читаются, и его отметка, снятая до
    /// чтения.
    fn read(
        &self,
        path: &Path,
        wanted: Option<Encoding>,
    ) -> io::Result<(Buffer, Option<DiskStamp>)>;
    fn write(&self, snapshot: &Snapshot) -> io::Result<Option<DiskStamp>>;
    /// Правленый текст - в каталог восстановления проекта `root`; отказ - в журнал.
    fn rescue(&self, root: &Path, text: &Snapshot);
    /// Слежка за каталогом: пути, которые сменились.
    fn watch(&self, root: PathBuf, feed: Feed<Vec<PathBuf>>);

    fn serve(&self, language: Language, feed: Feed<ServerSignal>);
    fn note(&self, server: SubId, note: Note);
    /// Отправляет серверу вопрос о месте файла; ответ - когда придёт.
    fn hover(&self, server: SubId, path: &Path, at: (usize, usize), answer: Later<ServerReply>);
    fn outline(&self, server: SubId, path: &Path, answer: Later<ServerReply>);
    /// Ответ на вопрос не нужен; вопрос мог быть уже отвечен.
    fn withdraw(&self, server: SubId, request: RequestId);

    /// Подписки больше нет: слежка снята, процесс погашен.
    fn stop(&self, id: SubId);
}
