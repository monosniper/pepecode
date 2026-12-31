//! Всё, чем редактор обращается к машине: типаж `System`, его настоящая реализация, окно и потоки
//! работ.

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

use pepe_lib::vcs::path::RepoPath;

use pepe_core::{Buffer, DiskEntry, EditHistory, FileEncoding, IndentationLayer, Snapshot};
use pepe_lib::config::settings::SettingsWrite;
pub use pepe_lib::diag::{
    CheckResults,
    checks::{CheckJob, CheckTarget},
};
pub use pepe_lib::format::{FormatError, FormatJob};
use pepe_lib::infra::failure::Failure;
use pepe_lib::lsp::registry::ServerEntry;
pub use pepe_lib::platform::{
    FileChange, SaveDialog,
    environment::Requirement,
    requirements::{InstallResult, Installable},
};
use pepe_lib::search::{files::ProjectFiles, scope::SearchScope};
pub use pepe_lib::session::rescue_files::{RescuedFile, RescuedFiles};
use pepe_lib::updates::{
    Description, SignedDescription, UpdateError, Version, app_version::AppVersion,
    local_time::LocalTime,
};
use pepe_lib::vcs::queries;
pub use pepe_lib::vcs::{
    args::GitArgs,
    connections::{GhLogin, GithubStatus, GitlabStatus, TokenStatus},
    git::MergeRequest,
    merge_requests::{InfoRefusal, PreparedRequest, RequestHead, RequestInfo},
    objects::{Object, ObjectRef},
    output::GitOutput,
    points::SavedPoint,
    review_copies::ReviewCopy,
    status::RepositoryStatus,
    user_command::{Observer, UserResult, refusal_text},
};
use pepe_lib::viewers::{
    archive::{ArchiveContents, Format},
    pdf::Document,
    preview::PreviewContent,
    preview_images::Images,
};
pub use pepe_lib::{
    files::Trash,
    files::disk::save::{FileStamp, WriteError},
    lang::grammars::GrammarFault,
    lang::syntax::{HighlightRequest, Language, LanguageChain, ParseResult},
};
use pepe_ui::{markdown::Block, picture::Picture, syntax::FileHighlight, text::UiLanguage};
use serde_json::Value;

#[cfg(test)]
pub(crate) use clipboard::SystemClipboard;
pub use clipboard::{ClipboardRead, ClipboardReadFn, ClipboardText};
pub use grammar_pool::GrammarPool;
#[cfg(feature = "measure")]
pub use headless::HeadlessWindow;
pub(crate) use launch::{EMPTY_WINDOW_FLAG, REQUEST_FLAG};
pub use launch::{Launch, LeftReview, dirs, flag_answer, take_debug_flag};
pub use project::{ProjectMatches, ProjectQuery, Replacement};
#[cfg(test)]
pub(crate) use project::{has_matches, replace_in_file, search_project};
pub use real_system::RealSystem;
pub use server_messages::{
    DocumentNotice, FileStructure, Inlays, KnownServerFeatures, ServerAnswer, ServerEvent,
    ServerNotification, ServerReply, ServerStart, notification, refusal,
};
#[cfg(test)]
pub(crate) use window::title;
pub use window::{ApplyFn, RestartArgumentsFn, StartupTask, run};

use crate::exec::work::{PendingReply, RequestId, SubscriptionId, SubscriptionSender};

/// Вывод команды git; `None` - команда не удалась. Такой ответ не сохраняется.
#[derive(Clone, Debug, PartialEq)]
pub struct GitAnswer(pub Option<GitOutput>);

/// Состояние репозитория вместе с подмодулями; `None` - git не ответил. Такой ответ не сохраняется.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusAnswer(pub Option<Arc<RepositoryStatus>>);

/// Файлы директории, вместо содержимого которых на диске лежат указатели Git LFS.
#[derive(Clone, Debug, PartialEq)]
pub struct FoundPointers(pub Vec<PathBuf>);

/// Распакованный архив: директория и сколько записей пропущено, потому что их пути выходят за неё.
#[derive(Clone, Debug, PartialEq)]
pub struct UnpackedArchive {
    pub target: PathBuf,
    pub skipped_count: usize,
}

/// Можно ли отдать адрес программе по умолчанию: сайт или почта. Адреса приходят из чужих текстов, а
/// файл или другая схема запустили бы программу, о которой пользователь не просил.
pub fn is_web_address(address: &str) -> bool {
    let scheme = address.split_once(':').map(|(scheme, _)| scheme);

    scheme.is_some_and(|scheme| {
        ["http", "https", "mailto"]
            .iter()
            .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
    })
}

/// Будит цикл окна. Вызывать можно на любом потоке, когда циклу уже есть что забрать.
pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

/// Цвета строк файла на диске и его отметка при чтении; без цветов в `colors` `None`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileColors {
    pub stamp: Option<FileStamp>,
    pub colors: Option<Arc<FileHighlight>>,
}

/// Откуда запущен редактор.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateSetup {
    /// Есть ли в сборке ключ, которым проверяются выпуски.
    pub is_configured: bool,
    /// Каталог установленных версий; `None` - программа собрана из исходников.
    pub versions: Option<PathBuf>,
}

/// О чём сообщила слежка за каталогами.
#[derive(Clone, Debug)]
pub enum WatchEvent {
    Paths(Vec<FileChange>),
    /// Часть событий потеряна, и какие пути сменились, неизвестно. Касается всех каталогов сразу,
    /// поэтому приходит только в одну подписку.
    EventsLost,
    /// За каталогом следить не удалось. Приходит только в одну подписку: причина у всех одна.
    Refused(Failure),
}

impl dyn System + '_ {
    /// Задаёт git вопрос о репозитории с каталогом `dir`; ответа ждёт не дольше `limit`.
    pub fn ask_git<T>(
        &self,
        dir: &Path,
        query: &queries::Query<T>,
        limit: Duration,
    ) -> Result<T, Failure> {
        query.parse(&self.git_query(dir, query.args(), limit)?)
    }
}

/// Операционная система. В ней же и корзина (`Trash`).
pub trait System: Trash + Send + Sync {
    fn now(&self) -> Instant;
    /// Версия запущенного редактора.
    fn app_version(&self) -> AppVersion;
    /// Язык интерфейса, принятый в системе.
    fn ui_language(&self) -> UiLanguage;

    fn list_dir(&self, dir: &Path) -> io::Result<Vec<DiskEntry>>;

    /// Отметка файла; `None` - файла нет, ошибка - неизвестно, есть ли он.
    fn stamp(&self, path: &Path) -> io::Result<Option<FileStamp>>;
    /// Текст файла и его отметка, снятая до чтения. Если задана кодировка `encoding` и байты в ней
    /// читаются, текст читается в ней. Нет файла - ошибка `NotFound`.
    fn read(&self, path: &Path, encoding: Option<FileEncoding>) -> io::Result<(Buffer, FileStamp)>;
    /// Отступ, который задают файлу `path` файлы `.editorconfig` его каталога и каталогов выше.
    fn editorconfig(&self, path: &Path) -> IndentationLayer;
    /// Создаёт файл с текстом `text`. Файл, который уже есть, не трогает.
    fn create(&self, path: &Path, text: &str) -> io::Result<()>;
    /// Пишет файл или создаёт его. Файл только для чтения пишет, только если `overwrite_read_only`.
    /// Если к самой записи отметка файла уже не `expected`, он остаётся как есть.
    /// Возвращает отметку записанного.
    fn write(
        &self,
        snapshot: &Snapshot,
        overwrite_read_only: bool,
        expected: Option<Option<FileStamp>>,
    ) -> Result<FileStamp, WriteError>;
    /// Текст файла настроек `file`.
    fn read_settings(&self, file: &Path) -> io::Result<String>;
    /// Записывает значения в файл настроек. Возвращает новый текст файла или текст отказа.
    fn write_settings(&self, write: &SettingsWrite) -> Result<String, Failure>;
    /// Пишет аварийную копию правленого текста и истории его правок в каталог восстановления проекта
    /// `root` взамен прежней копии этого окна; `false` - не записана, о чём сказано в журнале.
    fn rescue(&self, root: &Path, text: &Snapshot, history: Option<&EditHistory>) -> bool;
    /// Удаляет аварийную копию файла `path`, сделанную этим окном, если она не новее текста
    /// `revision`.
    fn forget_own_rescued(&self, path: &Path, revision: u64);
    /// Копии, оставшиеся после сбоя: аварийные - проекта `root`, резервные - все. Копий открытых
    /// окон среди них нет.
    fn rescued_files(&self, root: &Path) -> RescuedFiles;
    /// Удаляет копии `copies`, найденные `rescued_files`.
    fn forget_rescued(&self, copies: &[PathBuf]);
    /// Файл журнала редактора; `None` - каталога состояния нет.
    fn journal(&self) -> Option<PathBuf>;
    /// Читает файл каталога состояния; `name` - путь от него. `None` - нет каталога или файла,
    /// ошибка - файл есть, но не прочитан: с ней возвращается текст отказа.
    fn read_state(&self, name: &Path) -> Result<Option<Vec<u8>>, Failure>;
    /// Заменяет файлы каталога состояния, пути даны от него; об ошибке сообщает только журналу.
    fn write_state(&self, files: &[(PathBuf, Vec<u8>)]) -> bool;
    /// Заменяет файл каталога состояния на то, что `change` делает из прежнего содержимого; если
    /// файла нет, оно пустое. Другое окно в это время файл не меняет. Файл, который не прочитан,
    /// остаётся прежним; об ошибке сообщает только журналу.
    /// `false` - файл не прочитан или не записан.
    fn update_state(&self, name: &Path, change: &dyn Fn(&[u8]) -> Vec<u8>) -> bool;
    fn is_dir(&self, path: &Path) -> bool;
    fn home(&self) -> Option<PathBuf>;
    /// Каталог, который пользователь выбрал в окошке системы; `None` - передумал.
    fn choose_folder(&self) -> Result<Option<PathBuf>, Failure>;
    /// Файл, который пользователь выбрал в системном окне сохранения; `None` - передумал. Ошибка -
    /// окно не открылось. О замене существующего файла спрашивает само окно.
    fn choose_save_path(&self, dialog: &SaveDialog) -> Result<Option<PathBuf>, Failure>;
    /// Показывает системное окно выбора файла программы `program`; `None` - он не выбран. Ошибка -
    /// окно не открылось.
    fn choose_program(&self, program: &str) -> Result<Option<PathBuf>, Failure>;
    /// Разбирает текст. Если `install_number` - номер установки грамматик - больше прежнего,
    /// грамматики готовятся заново. Если грамматику языка не подготовить, первый разбор вернёт
    /// ошибку, а следующие - текст без цветов. Ошибка разбора `is_background`, о котором
    /// пользователю не говорят, достанется ещё и первому обычному.
    fn highlight(
        &self,
        request: &HighlightRequest,
        install_number: u64,
        is_background: bool,
    ) -> Result<ParseResult, Failure>;
    /// Кладёт текст в буфер обмена и не ждёт конца. Просьбы к буферу исполняются по порядку.
    fn copy(&self, text: ClipboardText);
    /// Просит прочитать буфер обмена. Просьба встаёт в очередь сразу, а ответа ждёт возвращённая
    /// функция - на потоке очереди работ.
    fn paste(&self) -> ClipboardReadFn;
    /// Файлы области `scope` проекта `root`, пути от него. `is_needed` говорит, нужен ли ещё ответ. Ошибка - git не
    /// ответил.
    fn list_project_files(
        &self,
        root: &Path,
        scope: &SearchScope,
        is_needed: &dyn Fn() -> bool,
    ) -> Result<ProjectFiles, Failure>;
    fn search_project(
        &self,
        query: &ProjectQuery,
        is_needed: &(dyn Fn() -> bool + Sync),
    ) -> ProjectMatches;
    /// Есть ли в файле `path` что менять.
    fn has_matches(&self, path: &Path, replacement: &Replacement) -> bool;
    /// Заменяет найденное в файле `path` и возвращает число замен или текст отказа. Если файл за
    /// это время сменился, он не пишется.
    fn replace_in_file(&self, path: &Path, replacement: &Replacement) -> Result<usize, Failure>;
    /// Следит за тем, что лежит прямо в каталоге `dir`.
    fn watch(&self, dir: PathBuf, sender: SubscriptionSender<WatchEvent>);

    /// Запускает процесс сервера языка.
    fn start_server(&self, start: ServerStart, sender: SubscriptionSender<ServerEvent>);
    fn notify_server(&self, server: SubscriptionId, notice: DocumentNotice);
    /// Отправляет серверу вопрос `method`. Ответ или текст отказа придёт в `reply`.
    fn ask_server(
        &self,
        server: SubscriptionId,
        method: &'static str,
        params: Value,
        reply: PendingReply<Result<Value, Failure>>,
    );
    /// Сообщает серверу, что ответ на вопрос не нужен. Он мог уже и прийти.
    fn cancel_request(&self, server: SubscriptionId, request: RequestId);

    /// Команда запуска сервера `entry` для проекта `root`. Если его нет, сначала ставит его.
    fn find_or_install_server(
        &self,
        entry: &ServerEntry,
        root: &Path,
    ) -> Result<Vec<OsString>, Failure>;
    /// Проверяет, что из нужного редактору есть на машине; `git_lfs` - путь программы из настроек.
    fn check_environment(&self, git_lfs: &str, servers: &[ServerEntry]) -> Vec<Requirement>;
    /// Грамматики языков, которых нет или которые редактору не подходят.
    fn grammar_faults(&self) -> Vec<GrammarFault>;
    /// Собирает негодные грамматики заново; может идти долго.
    fn restore_grammars(&self) -> Result<(), Failure>;
    /// Ставит недостающее; может идти долго.
    fn install(&self, installable: Installable) -> InstallResult;
    /// Открывает сайт или письмо программой по умолчанию; прочие адреса отвергает
    /// (`is_web_address`).
    fn open_url(&self, address: &str) -> Result<(), Failure>;
    /// Форматирует текст программой задания и возвращает новый текст целиком.
    fn format(&self, job: &FormatJob) -> Result<String, FormatError>;
    /// Программа задания, которая лежит в самом проекте; `None` - такой нет.
    fn project_formatter(&self, job: &FormatJob) -> Option<PathBuf>;
    /// Запускает для файлов задания команды проверки кода из настроек, пока `is_needed`.
    fn run_checks(&self, job: CheckJob, is_needed: &dyn Fn() -> bool) -> CheckResults;

    fn picture(&self, path: &Path) -> Result<Picture, Failure>;
    /// Кадр из видео и строка сведений о нём ("2:35 · h264"). Нужны ffprobe и ffmpeg.
    fn video_preview(&self, path: &Path) -> Result<(Picture, String), Failure>;
    /// Содержимое архива и имя каталога, в который он распакуется.
    fn archive(&self, path: &Path, format: Format) -> (Result<ArchiveContents, Failure>, String);
    /// Распаковывает архив рядом с ним. Возвращает итог и имя каталога для следующей распаковки.
    fn unpack(&self, path: &Path, format: Format) -> (Result<UnpackedArchive, Failure>, String);
    /// Открывает файл программой, которую для него выбрала система.
    fn open_externally(&self, path: &Path) -> Result<(), Failure>;
    /// Выполняет служебную команду git в каталоге `dir` не дольше `limit`. Программы, которые
    /// задаёт репозиторий, не запускаются. Возвращает вывод или текст отказа.
    fn git(&self, dir: &Path, arguments: &[&str], limit: Duration) -> Result<String, Failure>;
    /// То же, что `git`, для собранной команды; вывод - байты, и читает их вопрос, которому она
    /// принадлежит (`ask_git`).
    fn git_query(&self, dir: &Path, args: &GitArgs, limit: Duration) -> Result<GitOutput, Failure>;
    /// Почему с установленным git редактор не работает: он слишком старый.
    fn git_refusal(&self) -> Option<Failure>;
    /// Выполняет команду git, о которой попросил пользователь: хуки и фильтры репозитория работают,
    /// как в терминале. `input` передаётся ей в stdin, а ход и остановка идут через `observer`.
    /// `Err` - git не запустился.
    fn git_for_user(
        &self,
        dir: &Path,
        arguments: &[&str],
        input: Option<&str>,
        observer: &Observer,
    ) -> Result<UserResult, Failure>;
    /// То же, что `git_for_user`, для собранной команды: ввод у неё свой.
    fn git_command_for_user(
        &self,
        dir: &Path,
        args: &GitArgs,
        observer: &Observer,
    ) -> Result<UserResult, Failure>;
    /// Содержимое файла из истории или индекса репозитория `dir`: `name` - `HEAD:путь` или
    /// `:0:путь`, где путь - от корня репозитория.
    fn git_object(&self, dir: &Path, name: &str) -> Result<Object, Failure>;
    /// То же, что `git_object`, для собранного имени.
    fn git_object_ref(&self, dir: &Path, object: &ObjectRef) -> Result<Object, Failure>;
    /// Файлы директории `dir`, вместо которых лежат указатели Git LFS.
    fn lfs_pointers(&self, dir: &Path) -> Vec<PathBuf>;
    /// Дерево git всей рабочей копии `toplevel` вместе с новыми файлами; индекс не меняется.
    fn working_tree(&self, toplevel: &Path, git_dir: &Path) -> Result<String, Failure>;
    /// Убирает замок индекса, который оставил убитый git. Ошибка - в рабочей копии ещё работает
    /// другая команда git.
    fn release_index(&self, toplevel: &Path, git_dir: &Path) -> Result<(), Failure>;
    /// Ставит точку - снимок рабочей копии перед тем, что названо в `reason`.
    fn make_point(
        &self,
        toplevel: &Path,
        git_dir: &Path,
        reason: &str,
        observer: &Observer,
    ) -> Result<Option<SavedPoint>, Failure>;
    /// Сколько строк в каждом из файлов `paths`, пути от `root`; у двоичных и огромных - ноль.
    fn line_counts(&self, root: &Path, paths: &[RepoPath]) -> Vec<usize>;
    /// Переключает проект `root` на ветку `name`. С `remote` заводит её от уже загруженной ветки
    /// этого удалённого. Хуки репозитория работают, как в терминале.
    fn checkout(&self, root: &Path, name: &str, remote: Option<&str>) -> Result<(), Failure>;
    /// Название и ветки запроса от GitLab, если известен токен его узла; `gitlab` - узел из настроек.
    /// `on_asked` вызывается, когда токен нашёлся и вопрос уходит серверу.
    fn request_info(
        &self,
        request: &MergeRequest,
        gitlab: &str,
        on_asked: &dyn Fn(),
    ) -> Result<Option<RequestInfo>, InfoRefusal>;
    /// Закрыт ли запрос на GitLab или уже слит; `None` - токена нет, и ответа не будет.
    fn is_request_closed(
        &self,
        request: &MergeRequest,
        gitlab: &str,
    ) -> Result<Option<bool>, InfoRefusal>;
    /// Последний коммит запроса на сервере; сам запрос не скачивается.
    fn request_head(
        &self,
        root: Option<&Path>,
        request: &MergeRequest,
        gitlab: &str,
    ) -> Result<RequestHead, InfoRefusal>;
    /// Скачивает запрос на слияние; `info` - сведения GitLab.
    fn prepare_request(
        &self,
        root: Option<&Path>,
        request: &MergeRequest,
        info: Option<RequestInfo>,
    ) -> Result<PreparedRequest, Failure>;
    /// Скачивает свежее состояние запроса и кладёт его в копию `copy`, если она ещё показывает его.
    /// `places` - проект, из которого запрос открыт, и репозиторий открытого запроса.
    fn refresh_request(
        &self,
        places: (&Path, &Path),
        request: &MergeRequest,
        info: Option<RequestInfo>,
        copy: &ReviewCopy,
    ) -> Result<PreparedRequest, Failure>;
    /// Раскладывает скачанный запрос, открытый из проекта `project`, в копии просмотра; `current` -
    /// копия, занятая этим окном.
    fn lay_out_request(
        &self,
        request: &PreparedRequest,
        project: &Path,
        current: Option<Arc<ReviewCopy>>,
    ) -> Result<Arc<ReviewCopy>, Failure>;
    /// Открывает ещё одно окно редактора с проектом `root` и ждёт, пока его закроют.
    fn open_window(&self, root: &Path) -> Result<(), Failure>;
    /// Разбирает текст `text` файла `path` для предпросмотра. Картинки Markdown читает с диска
    /// через кэш `images` и возвращает его для следующего разбора.
    fn preview(&self, path: &Path, text: &str, images: Images) -> (PreviewContent, Images);
    /// Разобранный Markdown файла страницы `path`.
    fn markdown_page(&self, path: &Path) -> Result<Arc<Vec<Block>>, Failure>;
    /// Документ PDF и размеры его страниц в пунктах.
    fn pdf(&self, path: &Path) -> Result<(Document, Vec<(f32, f32)>), Failure>;
    /// Рисует страницу `page` шириной `width` пикселей; `None` - не удалось.
    fn page(&self, document: &Document, page: usize, width: usize) -> Option<Picture>;
    /// Проверяет ключ SSH на GitHub и вход в `gh`.
    fn github_status(&self) -> GithubStatus;
    /// Проверяет ключ SSH и токен узла GitLab; `is_configured` - узел назван в настройках.
    fn gitlab_status(&self, host: &str, is_configured: bool) -> GitlabStatus;
    /// Запоминает токен узла в связке ключей системы, а пустой - забывает.
    fn save_token(&self, host: &str, token: &str) -> Result<(), Failure>;

    /// Список изменений запущенной версии и всех прежних, как в `CHANGELOG.md`.
    fn changelog(&self) -> &'static str;
    /// Который час; `None` - узнать не удалось.
    fn local_time(&self) -> Option<LocalTime>;
    /// Откуда запущен редактор и есть ли чем проверить выпуски.
    fn update_setup(&self) -> UpdateSetup;
    /// Версия, на которую ведёт команда `pepe`; `None` - не на установленную.
    fn linked_version(&self) -> Option<Version>;
    /// Скачивает описание последнего выпуска.
    fn fetch_description(&self) -> Result<SignedDescription, UpdateError>;
    /// Проверяет подпись описания и разбирает его.
    fn open_description(&self, signed: &SignedDescription) -> Result<Description, UpdateError>;
    /// Скачивает архив версии и сверяет его сумму. Число скачанных байт отдаёт в `report`, а когда
    /// `is_needed` ответит, что архив не нужен, бросает загрузку. Возвращает путь архива.
    fn download_update(
        &self,
        description: &Description,
        report: &dyn Fn(usize),
        is_needed: &dyn Fn() -> bool,
    ) -> Result<PathBuf, UpdateError>;
    /// Ставит версию `version` из скачанного архива и переводит на неё команду `pepe`.
    fn install_update(&self, version: &Version, archive: &Path) -> Result<(), UpdateError>;

    /// Пишет Markdown `text` файлом страницы `name` в каталог состояния и возвращает её путь: такой
    /// файл открывается вкладкой с оформленным текстом.
    fn write_markdown_page(&self, name: &str, text: &str) -> Result<PathBuf, Failure>;

    /// Подписка закрыта: останавливает её слежку или процесс.
    fn stop_subscription(&self, id: SubscriptionId);
}
