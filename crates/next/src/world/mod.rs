//! Край: часы, файлы и слежка, процессы серверов языка.

mod board;
mod cycle;
mod edge;
mod files;
mod first;
mod grammars;
mod lanes;
mod launch;
#[cfg(test)]
#[path = "../scenarios/edge.rs"]
mod scenarios;
mod serve;
mod watch;
mod window;

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::{Buffer, Encoding, Snapshot};
pub use pepe_lib::{
    files::disk::save::Stamp as DiskStamp,
    lang::syntax::{Language, ParseResult, Request},
};
use pepe_ui::syntax::Colors;

#[cfg(test)]
pub(crate) use board::Board;
pub use board::{Clip, Pasted, Pasting};
pub use edge::Edge;
pub use first::{Dirs, dirs};
pub use grammars::Highlighting;
pub use launch::Launch;
#[cfg(test)]
pub(crate) use window::title;
pub use window::{Late, Then, run};

use crate::exec::work::{Feed, Later, RequestId, SubId};

/// Будит цикл окна; зовётся с любого потока после того, как ему есть что забрать.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Ответ сервера языка; `None` - сказать нечего.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerReply(pub Option<String>);

/// Цвета строк файла на диске и его отметка; `None` в цветах - их нет.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileColors {
    pub stamp: Option<DiskStamp>,
    pub colors: Option<Arc<Colors>>,
}

/// Что прислал процесс сервера сам.
#[derive(Debug)]
pub enum ServerSignal {
    /// Замечания к тексту `revision`: строка и текст.
    Problems {
        path: PathBuf,
        revision: u64,
        lines: Vec<(usize, String)>,
    },
    /// Сервер готов к вопросам; его имя.
    Ready(String),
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

/// Уведомление серверу языка.
#[derive(Debug)]
pub enum Note {
    Open(Snapshot),
    Change(Snapshot),
    Close(PathBuf),
}

pub trait World: Send + Sync {
    fn now(&self) -> Instant;

    /// Отметка файла; `None` - файла нет, отказ - не узнать, есть ли он.
    fn stamp(&self, path: &Path) -> io::Result<Option<DiskStamp>>;
    /// Текст файла в кодировке `wanted`, если байты в ней читаются, и его отметка, снятая до
    /// чтения; файла нет - `NotFound`.
    fn read(&self, path: &Path, wanted: Option<Encoding>) -> io::Result<(Buffer, DiskStamp)>;
    /// Пишет файл, создавая его, если его нет; итог - отметка записанного.
    fn write(&self, snapshot: &Snapshot) -> io::Result<DiskStamp>;
    /// Правленый текст - в каталог восстановления проекта `root`; отказ - в журнал.
    fn rescue(&self, root: &Path, text: &Snapshot);
    /// Разбор текста; грамматики готовятся заново, когда `installed` - номер их установки - больше
    /// прежнего. Отказ, если грамматика языка не готовится; повторный - текст без цветов.
    fn highlight(&self, request: &Request, installed: u64) -> Result<ParseResult, String>;
    /// Текст - в буфер обмена; просьбы к буферу исполняются по порядку, эта не ждёт.
    fn copy(&self, clip: Clip);
    /// Просьба прочитать буфер обмена: встаёт на место сразу, ответа ждёт поток полосы.
    fn paste(&self) -> Pasting;
    /// Слежка за каталогом.
    fn watch(&self, root: PathBuf, feed: Feed<Watched>);

    /// Процесс сервера языка для проекта `root`.
    fn serve(&self, root: &Path, language: Language, feed: Feed<ServerSignal>);
    fn note(&self, server: SubId, note: Note);
    /// Отправляет серверу вопрос о месте файла; ответ - когда придёт.
    fn hover(&self, server: SubId, path: &Path, at: (usize, usize), answer: Later<ServerReply>);
    fn outline(&self, server: SubId, path: &Path, answer: Later<ServerReply>);
    /// Ответ на вопрос не нужен; вопрос мог быть уже отвечен.
    fn withdraw(&self, server: SubId, request: RequestId);

    /// Подписки больше нет: слежка снята, процесс погашен.
    fn stop(&self, id: SubId);
}
