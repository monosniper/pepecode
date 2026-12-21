//! Край: часы, файлы и слежка, процессы серверов языка.

#[cfg(feature = "measure")]
mod bench;
mod board;
mod chat;
mod cycle;
mod edge;
mod grammars;
mod lanes;
mod launch;
mod project;
mod said;
#[cfg(test)]
#[path = "../scenarios/edge.rs"]
mod scenarios;
mod serve;
pub(crate) mod store;
mod watch;
mod window;

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::{Buffer, Encoding, Entry, Snapshot};
pub use pepe_lib::chat::ChatUpdate;
pub use pepe_lib::diag::{
    CheckResults,
    checks::{Job, Target as CheckTarget},
};
use pepe_lib::lsp::registry::Entry as Served;
pub use pepe_lib::platform::{
    FileChange,
    environment::Requirement,
    needs::{Installed, Missing},
};
pub use pepe_lib::session::rescue_files::RescuedFile;
pub use pepe_lib::vcs::branch_review::Target;
use pepe_lib::viewers::{
    archive::{Format, Listing},
    pdf::Document,
    preview::Preview,
    preview_images::Images,
};
pub use pepe_lib::{
    files::Bin,
    files::disk::save::Stamp as DiskStamp,
    lang::syntax::{Language, ParseResult, Request},
};
use pepe_ui::{picture::Picture, syntax::Colors};
use serde_json::Value;

#[cfg(feature = "measure")]
pub use bench::Bench;
#[cfg(test)]
pub(crate) use board::Board;
pub use board::{Clip, Pasted, Pasting};
#[cfg(test)]
pub(crate) use chat::saved;
pub use edge::Edge;
pub use grammars::GrammarPool;
pub use launch::{Launch, dirs};
pub use project::{Grep, Grepped, Swap};
#[cfg(test)]
pub(crate) use project::{fits, grep, swap};
pub use said::{Abilities, Found, Inlays, Note, ServerReply, ServerSignal, Start, notice, refusal};
#[cfg(test)]
pub(crate) use window::title;
pub use window::{Late, Then, run};

use crate::exec::work::{PendingReply, RequestId, SubscriptionId, SubscriptionSender};

/// Вывод команды git; `None` - отказ, он не помнится.
#[derive(Clone, Debug, PartialEq)]
pub struct GitSaid(pub Option<String>);

/// Подготовленный просмотр: рабочий каталог, ревизия сравнения и подпись, или отказ словами.
pub type Prepared = Result<(PathBuf, Option<String>, String), String>;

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
    Paths(Vec<FileChange>),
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
    /// Создаёт файл с текстом `text`, если его нет; существующий не трогает.
    fn create(&self, path: &Path, text: &str) -> io::Result<()>;
    /// Пишет файл, создавая его, если его нет; итог - отметка записанного.
    fn write(&self, snapshot: &Snapshot) -> io::Result<DiskStamp>;
    /// Значения - в файл настроек `file` (`None` удаляет строки ключа); итог - новый текст файла
    /// или отказ словами.
    fn settings(&self, file: &Path, values: &[(String, Option<String>)]) -> Result<String, String>;
    /// Правленый текст - в каталог восстановления проекта `root`; отказ - в журнал.
    fn rescue(&self, root: &Path, text: &Snapshot);
    /// Спасённое проекта `root`.
    fn rescued(&self, root: &Path) -> Vec<RescuedFile>;
    /// Спасённое проекта `root` о файлах `files` больше не нужно - если оно то же: спасённое
    /// позже остаётся.
    fn forget_rescued(&self, root: &Path, files: &[RescuedFile]);
    /// Файл каталога состояния, путь от него; нет каталога или файла - `None`.
    fn recall(&self, name: &Path) -> Option<Vec<u8>>;
    /// Файлы каталога состояния, пути от него, - заменой; отказ - в журнал.
    fn keep(&self, files: &[(PathBuf, Vec<u8>)]);
    /// Есть ли каталог `path`.
    fn is_dir(&self, path: &Path) -> bool;
    /// Домашний каталог пользователя.
    fn home(&self) -> Option<PathBuf>;
    /// Каталог, выбранный пользователем в окошке системы; передумал - `None`.
    fn choose_folder(&self) -> Option<PathBuf>;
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
    fn watch(&self, dir: PathBuf, feed: SubscriptionSender<Watched>);

    /// Процесс сервера языка.
    fn serve(&self, start: Start, feed: SubscriptionSender<ServerSignal>);
    fn note(&self, server: SubscriptionId, note: Note);
    /// Отправляет серверу вопрос `method`; ответ или слова отказа - когда придут.
    fn ask(
        &self,
        server: SubscriptionId,
        method: &'static str,
        params: Value,
        answer: PendingReply<Result<Value, String>>,
    );
    /// Ответ на вопрос не нужен; вопрос мог быть уже отвечен.
    fn withdraw(&self, server: SubscriptionId, request: RequestId);

    /// Стенограмма нового чата в каталоге `home`: имя - номер новой сессии, первая строка -
    /// `title`.
    fn script(&self, home: &Path, title: &str) -> Result<PathBuf, String>;
    /// Процесс чата; сказанное им дописывается и в файл стенограммы.
    fn chat(&self, start: ChatStart, feed: SubscriptionSender<ChatSignal>);
    /// Сообщение пользователя чату.
    fn say(&self, chat: SubscriptionId, text: &str);
    /// Ответ на запрос разрешения `id`: при согласии - входные данные вызова.
    fn permit(&self, chat: SubscriptionId, id: &str, input: Option<Value>);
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
    /// Прогоняет свои проверки кода задания: команды из настроек по его файлам.
    fn inspect(&self, job: Job) -> CheckResults;

    /// Картинка файла.
    fn picture(&self, path: &Path) -> Result<Picture, String>;
    /// Кадр-превью видео и строка сведений о нём ("2:35 · h264"); ffprobe и ffmpeg.
    fn video(&self, path: &Path) -> Result<(Picture, String), String>;
    /// Содержимое архива и имя места, куда ляжет распаковка.
    fn archive(&self, path: &Path, format: Format) -> (Result<Listing, String>, String);
    /// Распаковка архива рядом с ним: место распакованного и имя места следующей распаковки.
    fn unpack(&self, path: &Path, format: Format) -> (Result<PathBuf, String>, String);
    /// Открывает файл программой системы.
    fn play(&self, path: &Path) -> Result<(), String>;
    /// Служебная команда git в каталоге `dir` без хуков репозитория, со сроком `limit`: вывод
    /// или отказ словами.
    fn git(&self, dir: &Path, arguments: &[&str], limit: Duration) -> Result<String, String>;
    /// Проект `root` - на ветку `name`; ветка origin (`remote`) сначала забирается и заводится
    /// локально. Хуки репозитория работают, как в терминале.
    fn checkout(&self, root: &Path, name: &str, remote: bool) -> Result<(), String>;
    /// Рабочий каталог просмотра `target` для проекта `root`: путь, ревизия сравнения, подпись;
    /// `step` - номер начатого шага.
    fn prepare(&self, root: Option<&Path>, target: &Target, step: &dyn Fn(usize)) -> Prepared;
    /// Ещё одно окно редактора с проектом `root`, просмотр от `base` с подписью `label`; ждёт
    /// его конца, итог - отказ словами.
    fn launch(&self, root: &Path, base: Option<&str>, label: Option<&str>) -> Result<(), String>;
    /// Разбор текста `text` файла `path` для предпросмотра; картинки Markdown - с диска через
    /// кэш `images`, он возвращается следующему разбору.
    fn preview(&self, path: &Path, text: &str, images: Images) -> (Preview, Images);
    /// Документ PDF и размеры его страниц в пунктах.
    fn pdf(&self, path: &Path) -> Result<(Document, Vec<(f32, f32)>), String>;
    /// Страница `page` документа шириной `width` пикселей; `None` - её не нарисовать.
    fn page(&self, document: &Document, page: usize, width: usize) -> Option<Picture>;
    /// Отчёт о подключениях: git, GitHub, GitLab узла `gitlab`, ключи SSH; `root` - проект.
    fn connections(&self, root: Option<&Path>, gitlab: &str) -> String;

    /// Подписки больше нет: слежка снята, процесс погашен.
    fn stop(&self, id: SubscriptionId);
}
