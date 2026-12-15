//! Край: часы, файлы и слежка, процессы серверов языка, мерка шрифта.

use std::{
    io,
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Buffer, Encoding, Snapshot};
pub use pepe_lib::{files::disk::save::Stamp as DiskStamp, lang::syntax::Language};

use crate::exec::work::{Feed, Later, RequestId, SubId};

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

/// Что сказала слежка.
#[derive(Clone, Debug)]
pub enum Watched {
    Paths(Vec<PathBuf>),
    /// Часть событий потеряна: какие пути сменились, не узнать.
    Lost,
}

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

    /// Отметка файла; `None` - файла нет, отказ - не узнать, есть ли он.
    fn stamp(&self, path: &Path) -> io::Result<Option<DiskStamp>>;
    /// Текст файла в кодировке `wanted`, если байты в ней читаются, и его отметка, снятая до
    /// чтения; файла нет - `NotFound`.
    fn read(&self, path: &Path, wanted: Option<Encoding>) -> io::Result<(Buffer, DiskStamp)>;
    /// Пишет файл, создавая его, если его нет; итог - отметка записанного.
    fn write(&self, snapshot: &Snapshot) -> io::Result<DiskStamp>;
    /// Правленый текст - в каталог восстановления проекта `root`; отказ - в журнал.
    fn rescue(&self, root: &Path, text: &Snapshot);
    /// Слежка за каталогом.
    fn watch(&self, root: PathBuf, feed: Feed<Watched>);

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
