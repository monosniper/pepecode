//! Край: часы, файлы и слежка, процессы серверов языка.

mod board;
mod chat;
mod cycle;
mod edge;
mod first;
mod grammars;
mod lanes;
mod launch;
mod project;
mod said;
#[cfg(test)]
#[path = "../scenarios/edge.rs"]
mod scenarios;
mod serve;
mod store;
mod watch;
mod window;

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::{Buffer, Encoding, Entry, Snapshot};
pub use pepe_lib::chat::ChatUpdate;
use pepe_lib::lsp::registry::Entry as Served;
pub use pepe_lib::platform::{
    Change,
    environment::Requirement,
    needs::{Installed, Missing},
};
pub use pepe_lib::{
    files::Bin,
    files::disk::save::Stamp as DiskStamp,
    lang::syntax::{Language, ParseResult, Request},
};
use pepe_ui::syntax::Colors;
use serde_json::Value;

#[cfg(test)]
pub(crate) use board::Board;
pub use board::{Clip, Pasted, Pasting};
#[cfg(test)]
pub(crate) use chat::saved;
pub use edge::Edge;
pub use first::{Dirs, dirs};
pub use grammars::Highlighting;
pub use launch::Launch;
pub use project::{Grep, Grepped, Swap};
#[cfg(test)]
pub(crate) use project::{fits, grep, swap};
pub use said::{Abilities, Found, Inlays, Note, ServerReply, ServerSignal, Start, notice, refusal};
#[cfg(test)]
pub(crate) use window::title;
pub use window::{Late, Then, run};

use crate::exec::work::{Feed, Later, RequestId, SubId};

/// Будит цикл окна; зовётся с любого потока после того, как ему есть что забрать.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Цвета строк файла на диске и его отметка; `None` в цветах - их нет.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileColors {
    pub stamp: Option<DiskStamp>,
    pub colors: Option<Arc<Colors>>,
}

/// Что сказала слежка.
#[derive(Clone, Debug)]
pub enum Watched {
    Paths(Vec<Change>),
    /// Часть событий потеряна: какие пути сменились, не узнать. Говорится один раз, а не каждой
    /// слежке: это обо всём.
    Lost,
}

/// Запуск чата: команда из настроек, каталог, в котором он работает, сессия и стенограмма, в
/// которую дописывается сказанное.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatStart {
    pub command: String,
    pub root: PathBuf,
    pub session: String,
    pub script: PathBuf,
}

/// Что сказал процесс чата; последним - `Update(ChatUpdate::Ended)`.
#[derive(Debug)]
pub enum ChatSignal {
    /// Процесс запущен или не смог.
    Launched(Result<(), String>),
    Update(ChatUpdate),
}

/// Край; корзина - его же (`Bin`).
pub trait World: Bin + Send + Sync {
    fn now(&self) -> Instant;

    /// Содержимое каталога.
    fn list(&self, dir: &Path) -> io::Result<Vec<Entry>>;

    /// Отметка файла; `None` - файла нет, отказ - не узнать, есть ли он.
    fn stamp(&self, path: &Path) -> io::Result<Option<DiskStamp>>;
    /// Текст файла в кодировке `wanted`, если байты в ней читаются, и его отметка, снятая до
    /// чтения; файла нет - `NotFound`.
    fn read(&self, path: &Path, wanted: Option<Encoding>) -> io::Result<(Buffer, DiskStamp)>;
    /// Пишет файл, создавая его, если его нет; итог - отметка записанного.
    fn write(&self, snapshot: &Snapshot) -> io::Result<DiskStamp>;
    /// Значения - в файл настроек `file` (`None` удаляет строки ключа); итог - новый текст файла
    /// или отказ словами.
    fn settings(&self, file: &Path, values: &[(String, Option<String>)]) -> Result<String, String>;
    /// Правленый текст - в каталог восстановления проекта `root`; отказ - в журнал.
    fn rescue(&self, root: &Path, text: &Snapshot);
    /// Разбор текста; грамматики готовятся заново, когда `installed` - номер их установки - больше
    /// прежнего. Отказ, если грамматика языка не готовится; повторный - текст без цветов.
    fn highlight(&self, request: &Request, installed: u64) -> Result<ParseResult, String>;
    /// Текст - в буфер обмена; просьбы к буферу исполняются по порядку, эта не ждёт.
    fn copy(&self, clip: Clip);
    /// Просьба прочитать буфер обмена: встаёт на место сразу, ответа ждёт поток полосы.
    fn paste(&self) -> Pasting;
    /// Файлы проекта `root`, пути от него, и обрезан ли обход; `still` - нужны ли они ещё.
    fn files(&self, root: &Path, still: &dyn Fn() -> bool) -> (Vec<PathBuf>, bool);
    fn grep(&self, grep: &Grep, still: &(dyn Fn() -> bool + Sync)) -> Grepped;
    /// Есть ли в файле `path` что менять.
    fn fits(&self, path: &Path, swap: &Swap) -> bool;
    /// Замена в файле `path`: сколько их сделано или отказ словами. Файл, сменившийся за время
    /// замены, не пишется.
    fn swap(&self, path: &Path, swap: &Swap) -> Result<usize, String>;
    /// Слежка за тем, что лежит прямо в каталоге `dir`.
    fn watch(&self, dir: PathBuf, feed: Feed<Watched>);

    /// Процесс сервера языка.
    fn serve(&self, start: Start, feed: Feed<ServerSignal>);
    fn note(&self, server: SubId, note: Note);
    /// Отправляет серверу вопрос `method`; ответ или слова отказа - когда придут.
    fn ask(
        &self,
        server: SubId,
        method: &'static str,
        params: Value,
        answer: Later<Result<Value, String>>,
    );
    /// Ответ на вопрос не нужен; вопрос мог быть уже отвечен.
    fn withdraw(&self, server: SubId, request: RequestId);

    /// Стенограмма нового чата в каталоге `home`: имя - номер новой сессии, первая строка -
    /// `title`.
    fn script(&self, home: &Path, title: &str) -> Result<PathBuf, String>;
    /// Процесс чата; сказанное им дописывается и в файл стенограммы.
    fn chat(&self, start: ChatStart, feed: Feed<ChatSignal>);
    /// Сообщение пользователя чату.
    fn say(&self, chat: SubId, text: &str);
    /// Ответ на запрос разрешения `id`: при согласии - входные данные вызова.
    fn permit(&self, chat: SubId, id: &str, input: Option<Value>);
    /// Сохранённые чаты каталога `home`: стенограмма и первая реплика, свежие сверху.
    fn chats(&self, home: &Path) -> Vec<(PathBuf, String)>;

    /// Команда сервера записи `entry`: найденного или поставленного.
    fn provide(&self, entry: &Served) -> Result<Vec<OsString>, String>;
    /// Что из нужного редактору есть на машине; `claude` - команда чата.
    fn survey(&self, claude: &str, servers: &[Served]) -> Vec<Requirement>;
    /// Ставит недостающее; может идти долго.
    fn install(&self, missing: Missing) -> Installed;
    /// Открывает страницу в браузере.
    fn browse(&self, address: &str) -> Result<(), String>;

    /// Подписки больше нет: слежка снята, процесс погашен.
    fn stop(&self, id: SubId);
}
