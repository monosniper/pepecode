//! Край: часы, файлы и слежка, процессы серверов языка, мерка шрифта.

use std::{
    io,
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};

use pepe_core::{Buffer, Snapshot};

use crate::{
    config::view::Language,
    exec::work::{Feed, Later, RequestId, SubId},
    servers::{msg::ServerSignal, view::ServerReply},
};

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
    /// Текст файла и его отметка, снятая до чтения.
    fn read(&self, path: &Path) -> io::Result<(Buffer, Option<DiskStamp>)>;
    fn write(&self, snapshot: &Snapshot) -> io::Result<Option<DiskStamp>>;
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
