//! Система: часы, файлы и слежка, процессы серверов языка.

mod chat_processes;
mod clipboard;
mod folder_watcher;
mod grammar_pool;
#[cfg(feature = "measure")]
mod headless;
mod launch;
mod project;
mod real_system;
#[cfg(test)]
#[path = "../scenarios/real_system.rs"]
mod scenarios;
mod server_messages;
mod server_processes;
pub(crate) mod store;
mod window;
mod window_loop;
mod worker_threads;

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::{Buffer, DiskEntry, FileEncoding, Snapshot};
pub use pepe_lib::chat::ChatUpdate;
pub use pepe_lib::diag::{
    CheckResults,
    checks::{CheckJob, CheckTarget},
};
use pepe_lib::lsp::registry::ServerEntry;
pub use pepe_lib::platform::{
    FileChange,
    environment::Requirement,
    requirements::{InstallResult, Installable},
};
pub use pepe_lib::session::rescue_files::RescuedFile;
pub use pepe_lib::vcs::branch_review::ReviewTarget;
use pepe_lib::viewers::{
    archive::{ArchiveContents, Format},
    pdf::Document,
    preview::PreviewContent,
    preview_images::Images,
};
pub use pepe_lib::{
    files::Trash,
    files::disk::save::{FileStamp, WriteError},
    lang::syntax::{HighlightRequest, Language, ParseResult},
};
use pepe_ui::{picture::Picture, syntax::FileHighlight};
use serde_json::Value;

#[cfg(test)]
pub(crate) use chat_processes::saved_chats;
#[cfg(test)]
pub(crate) use clipboard::SystemClipboard;
pub use clipboard::{ClipboardRead, ClipboardReadFn, ClipboardText};
pub use grammar_pool::GrammarPool;
#[cfg(feature = "measure")]
pub use headless::HeadlessWindow;
pub use launch::{Launch, dirs};
pub use project::{ProjectMatches, ProjectQuery, Replacement};
#[cfg(test)]
pub(crate) use project::{has_matches, replace_in_file, search_project};
pub use real_system::RealSystem;
pub use server_messages::{
    DocumentNotice, Inlays, KnownServerFeatures, ServerAnswer, ServerEvent, ServerReply,
    ServerStart, notification, refusal,
};
#[cfg(test)]
pub(crate) use window::title;
pub use window::{ApplyFn, StartupTask, run};

use crate::exec::work::{PendingReply, RequestId, SubscriptionId, SubscriptionSender};

/// Вывод команды git; `None` - отказ, он не помнится.
#[derive(Clone, Debug, PartialEq)]
pub struct GitOutput(pub Option<String>);

/// Подготовленный просмотр: рабочий каталог, ревизия сравнения и подпись, или отказ словами.
pub type PreparedReview = Result<(PathBuf, Option<String>, String), String>;

/// Будит цикл окна; зовётся с любого потока после того, как ему есть что забрать.
pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

/// Цвета строк файла на диске и его отметка; `None` в цветах - их нет.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileColors {
    pub stamp: Option<FileStamp>,
    pub colors: Option<Arc<FileHighlight>>,
}

/// Что сказала слежка.
#[derive(Clone, Debug)]
pub enum WatchEvent {
    Paths(Vec<FileChange>),
    /// Часть событий потеряна: какие пути сменились, не узнать. Говорится один раз, а не каждой
    /// слежке: это обо всём.
    EventsLost,
}

/// Запуск чата: команда из настроек, каталог, в котором он работает, сессия и стенограмма, в
/// которую дописываются ответы.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatStart {
    pub command: String,
    pub root: PathBuf,
    pub session: String,
    pub transcript: PathBuf,
}

/// Что сказал процесс чата; последним - `Update(ChatUpdate::Ended)`.
#[derive(Debug)]
pub enum ChatEvent {
    /// Процесс запущен или не смог.
    Launched(Result<(), String>),
    Update(ChatUpdate),
}

/// Система; корзина - её же (`Trash`).
pub trait System: Trash + Send + Sync {
    fn now(&self) -> Instant;

    /// Содержимое каталога.
    fn list_dir(&self, dir: &Path) -> io::Result<Vec<DiskEntry>>;

    /// Отметка файла; `None` - файла нет, отказ - не узнать, есть ли он.
    fn stamp(&self, path: &Path) -> io::Result<Option<FileStamp>>;
    /// Текст файла в кодировке `wanted`, если байты в ней читаются, и его отметка, снятая до
    /// чтения; файла нет - `NotFound`.
    fn read(&self, path: &Path, wanted: Option<FileEncoding>) -> io::Result<(Buffer, FileStamp)>;
    /// Создаёт файл с текстом `text`, если его нет; существующий не трогает.
    fn create(&self, path: &Path, text: &str) -> io::Result<()>;
    /// Пишет файл, создавая его, если его нет; файл только для чтения - лишь с
    /// `overwrite_read_only`. Итог - отметка записанного.
    fn write(
        &self,
        snapshot: &Snapshot,
        overwrite_read_only: bool,
    ) -> Result<FileStamp, WriteError>;
    /// Значения - в файл настроек `file` (`None` удаляет строки ключа); итог - новый текст файла
    /// или отказ словами.
    fn write_settings(
        &self,
        file: &Path,
        values: &[(String, Option<String>)],
    ) -> Result<String, String>;
    /// Правленый текст - в каталог восстановления проекта `root`; отказ - в журнал.
    fn rescue(&self, root: &Path, text: &Snapshot);
    /// Аварийные копии проекта `root`.
    fn rescued(&self, root: &Path) -> Vec<RescuedFile>;
    /// Аварийные копии проекта `root` файлов `files` больше не нужны - если они те же: записанные
    /// позже остаются.
    fn forget_rescued(&self, root: &Path, files: &[RescuedFile]);
    /// Файл каталога состояния, путь от него; нет каталога или файла - `None`.
    fn read_state(&self, name: &Path) -> Option<Vec<u8>>;
    /// Файлы каталога состояния, пути от него, - заменой; отказ - в журнал.
    fn write_state(&self, files: &[(PathBuf, Vec<u8>)]);
    /// Есть ли каталог `path`.
    fn is_dir(&self, path: &Path) -> bool;
    /// Домашний каталог пользователя.
    fn home(&self) -> Option<PathBuf>;
    /// Каталог, выбранный пользователем в окошке системы; передумал - `None`.
    fn choose_folder(&self) -> Option<PathBuf>;
    /// Разбор текста; грамматики готовятся заново, когда `installed` - номер их установки - больше
    /// прежнего. Отказ, если грамматика языка не готовится; повторный - текст без цветов.
    fn highlight(&self, request: &HighlightRequest, installed: u64) -> Result<ParseResult, String>;
    /// Текст - в буфер обмена; просьбы к буферу исполняются по порядку, эта не ждёт.
    fn copy(&self, clip: ClipboardText);
    /// Просьба прочитать буфер обмена: встаёт на место сразу, ответа ждёт поток очереди работ.
    fn paste(&self) -> ClipboardReadFn;
    /// Файлы проекта `root`, пути от него, и обрезан ли обход; `still` - нужны ли они ещё.
    fn list_project_files(&self, root: &Path, still: &dyn Fn() -> bool) -> (Vec<PathBuf>, bool);
    fn search_project(
        &self,
        grep: &ProjectQuery,
        still: &(dyn Fn() -> bool + Sync),
    ) -> ProjectMatches;
    /// Есть ли в файле `path` что менять.
    fn has_matches(&self, path: &Path, swap: &Replacement) -> bool;
    /// Замена в файле `path`: сколько их сделано или отказ словами. Файл, сменившийся за время
    /// замены, не пишется.
    fn replace_in_file(&self, path: &Path, swap: &Replacement) -> Result<usize, String>;
    /// Слежка за тем, что лежит прямо в каталоге `dir`.
    fn watch(&self, dir: PathBuf, feed: SubscriptionSender<WatchEvent>);

    /// Процесс сервера языка.
    fn start_server(&self, start: ServerStart, feed: SubscriptionSender<ServerEvent>);
    fn notify_server(&self, server: SubscriptionId, note: DocumentNotice);
    /// Отправляет серверу вопрос `method`; ответ или слова отказа - когда придут.
    fn ask_server(
        &self,
        server: SubscriptionId,
        method: &'static str,
        params: Value,
        answer: PendingReply<Result<Value, String>>,
    );
    /// Ответ на вопрос не нужен; вопрос мог быть уже отвечен.
    fn cancel_request(&self, server: SubscriptionId, request: RequestId);

    /// Стенограмма нового чата в каталоге `home`: имя - номер новой сессии, первая строка -
    /// `title`.
    fn create_transcript(&self, home: &Path, title: &str) -> Result<PathBuf, String>;
    /// Процесс чата; его ответы дописываются и в файл стенограммы.
    fn start_chat(&self, start: ChatStart, feed: SubscriptionSender<ChatEvent>);
    /// Сообщение пользователя чату.
    fn send_to_chat(&self, chat: SubscriptionId, text: &str);
    /// Ответ на запрос разрешения `id`: при согласии - входные данные вызова.
    fn answer_permission(&self, chat: SubscriptionId, id: &str, input: Option<Value>);
    /// Сохранённые чаты каталога `home`: стенограмма и первая реплика, свежие сверху.
    fn saved_chats(&self, home: &Path) -> Vec<(PathBuf, String)>;

    /// Команда сервера записи `entry`: найденного или поставленного.
    fn find_or_install_server(&self, entry: &ServerEntry) -> Result<Vec<OsString>, String>;
    /// Что из нужного редактору есть на машине; `claude` - команда чата.
    fn check_environment(&self, claude: &str, servers: &[ServerEntry]) -> Vec<Requirement>;
    /// Ставит недостающее; может идти долго.
    fn install(&self, missing: Installable) -> InstallResult;
    /// Открывает страницу в браузере.
    fn open_url(&self, address: &str) -> Result<(), String>;
    /// Прогоняет свои проверки кода задания: команды из настроек по его файлам.
    fn run_checks(&self, job: CheckJob) -> CheckResults;

    /// Картинка файла.
    fn picture(&self, path: &Path) -> Result<Picture, String>;
    /// Кадр-превью видео и строка сведений о нём ("2:35 · h264"); ffprobe и ffmpeg.
    fn video_preview(&self, path: &Path) -> Result<(Picture, String), String>;
    /// Содержимое архива и имя места, куда ляжет распаковка.
    fn archive(&self, path: &Path, format: Format) -> (Result<ArchiveContents, String>, String);
    /// Распаковка архива рядом с ним: место распакованного и имя места следующей распаковки.
    fn unpack(&self, path: &Path, format: Format) -> (Result<PathBuf, String>, String);
    /// Открывает файл программой системы.
    fn open_externally(&self, path: &Path) -> Result<(), String>;
    /// Служебная команда git в каталоге `dir` без программ репозитория, со сроком `limit`: вывод
    /// или отказ словами.
    fn git(&self, dir: &Path, arguments: &[&str], limit: Duration) -> Result<String, String>;
    /// Проект `root` - на ветку `name`; ветка origin (`remote`) сначала забирается и заводится
    /// локально. Хуки репозитория работают, как в терминале.
    fn checkout(&self, root: &Path, name: &str, remote: bool) -> Result<(), String>;
    /// Рабочий каталог просмотра `target` для проекта `root`: путь, ревизия сравнения, подпись;
    /// `step` - номер начатого шага.
    fn prepare_review(
        &self,
        root: Option<&Path>,
        target: &ReviewTarget,
        step: &dyn Fn(usize),
    ) -> PreparedReview;
    /// Ещё одно окно редактора с проектом `root`, просмотр от `base` с подписью `label`; ждёт
    /// его конца, итог - отказ словами.
    fn open_window(
        &self,
        root: &Path,
        base: Option<&str>,
        label: Option<&str>,
    ) -> Result<(), String>;
    /// Разбор текста `text` файла `path` для предпросмотра; картинки Markdown - с диска через
    /// кэш `images`, он возвращается следующему разбору.
    fn preview(&self, path: &Path, text: &str, images: Images) -> (PreviewContent, Images);
    /// Документ PDF и размеры его страниц в пунктах.
    fn pdf(&self, path: &Path) -> Result<(Document, Vec<(f32, f32)>), String>;
    /// Страница `page` документа шириной `width` пикселей; `None` - её не нарисовать.
    fn page(&self, document: &Document, page: usize, width: usize) -> Option<Picture>;
    /// Отчёт о подключениях: git, GitHub, GitLab узла `gitlab`, ключи SSH; `root` - проект.
    fn connections_report(&self, root: Option<&Path>, gitlab: &str) -> String;

    /// Подписки больше нет: слежка остановлена, процесс остановлен.
    fn stop_subscription(&self, id: SubscriptionId);
}
