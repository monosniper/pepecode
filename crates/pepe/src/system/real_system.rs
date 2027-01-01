//! Настоящая реализация `System`: часы, диск, слежка за ним и процессы этой машины.

use std::{
    env,
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use pepe_lib::vcs::path::RepoPath;

use crate::system::{GitArgs, GitOutput, ObjectRef};

use pepe_core::{Buffer, DiskEntry, EditHistory, FileEncoding, IndentationLayer, Snapshot};
use pepe_lib::{
    config::settings::{self, SettingsWrite},
    diag::checks,
    files::{Restorer, SystemTrash, Trash, disk::save, file_ops},
    format,
    infra::{
        clipboard::ClipboardHandle,
        failure::Failure,
        log,
        process::{self, LOCAL_TIMEOUT},
        process_log::ProcessLog,
    },
    lang::grammars,
    lsp::registry::{self, ServerEntry},
    platform::{self, environment, requirements},
    search::{
        files::{ProjectFiles, project_files},
        scope::SearchScope,
    },
    session::rescue_files::{WindowCopies, remove_copy},
    updates::{
        Description, Installation, SignedDescription, Source, UpdateError, Version,
        app_version::AppVersion, changelog, local_time::LocalTime,
    },
    vcs::{
        commands, connections, git, merge_requests,
        objects::Objects,
        remotes::RemoteBranch,
        review_copies, status, tokens,
        user_command::{self, USER_TIMEOUT},
    },
    viewers::{
        self,
        archive::{self, ArchiveContents, Format},
        pdf::Document,
        preview::{self, PreviewContent},
        preview_images::Images,
    },
};
use pepe_ui::{
    markdown::Block,
    picture::Picture,
    text::{Phrase, UiLanguage, UiText, shown},
};
use serde_json::Value;

use super::{
    CheckJob, CheckResults, ClipboardReadFn, ClipboardText, DocumentNotice, FileStamp, FormatError,
    FormatJob, GithubStatus, GitlabStatus, GrammarFault, GrammarPool, HighlightRequest,
    InfoRefusal, InstallResult, Installable, MergeRequest, Object, Observer, ParseResult,
    PreparedRequest, ProjectCode, ProjectMatches, ProjectQuery, Replacement, RequestHead,
    RequestInfo, Requirement, RescuedFiles, ReviewCopy, SaveDialog, SavedPoint, ServerEvent,
    ServerStart, System, UnpackedArchive, UpdateSetup, UserResult, WakeFn, WatchEvent, WriteError,
    clipboard::SystemClipboard, folder_watcher::FolderWatcher, is_web_address, project,
    server_processes::ServerProcesses, store,
};
use crate::exec::work::{PendingReply, RequestId, SubscriptionId, SubscriptionSender};

/// Грамматики одни на весь процесс, как и библиотеки, из которых они загружены: иначе каждая
/// система готовила бы их заново.
static GRAMMAR_POOL: LazyLock<GrammarPool> = LazyLock::new(GrammarPool::default);

/// Программа `name` из PATH и каталогов домашнего каталога, где их ставят.
fn find_program(name: &str) -> Option<PathBuf> {
    process::tool(name, &platform::home().unwrap_or_default())
}

pub struct RealSystem {
    state: Option<PathBuf>,
    watcher: FolderWatcher,
    servers: ServerProcesses,
    system_clipboard: Mutex<SystemClipboard>,
    /// Аварийные копии этого окна.
    copies: Mutex<WindowCopies>,
    /// Процессы, которые читают содержимое файлов из git.
    git_objects: Objects,
    /// На сколько замер перевёл часы вперёд.
    #[cfg(feature = "measure")]
    clock_shift: Mutex<std::time::Duration>,
}

impl RealSystem {
    pub fn new(state: Option<PathBuf>, wake: WakeFn) -> Self {
        RealSystem {
            state,
            watcher: FolderWatcher::new(wake.clone()),
            servers: ServerProcesses::new(wake),
            system_clipboard: Mutex::default(),
            copies: Mutex::default(),
            git_objects: Objects::default(),
            #[cfg(feature = "measure")]
            clock_shift: Mutex::default(),
        }
    }

    /// Переводит часы вперёд: мигание и плавная прокрутка в замере идут без ожидания.
    #[cfg(feature = "measure")]
    pub fn advance_clock(&self, duration: std::time::Duration) {
        *self
            .clock_shift
            .lock()
            .unwrap_or_else(PoisonError::into_inner) += duration;
    }

    /// Изображает потерю событий слежки ядром.
    #[cfg(test)]
    pub(super) fn report_lost_events(&self) {
        self.watcher.report_lost_events();
    }

    fn lock_clipboard(&self) -> MutexGuard<'_, SystemClipboard> {
        self.system_clipboard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn backups_dir(&self) -> Option<PathBuf> {
        store::backups_dir(self.state.as_deref())
    }

    /// Доступ окна к буферу обмена: подключить дисплей и остановить.
    pub(super) fn clipboard(&self) -> ClipboardHandle {
        self.lock_clipboard().link()
    }

    pub(super) fn saved_window(&self) -> Option<store::SavedWindow> {
        store::saved_window(self.state.as_deref())
    }

    /// Окно закрыто: останавливает процессы редактора.
    pub fn close(&self) {
        self.servers.close();
    }
}

impl Trash for RealSystem {
    fn discard(&self, path: &Path) -> Result<(), Failure> {
        SystemTrash.discard(path)
    }

    fn labels(&self, paths: &[PathBuf]) -> Vec<Option<OsString>> {
        SystemTrash.labels(paths)
    }

    fn restorer(&self) -> Restorer<'_> {
        SystemTrash.restorer()
    }
}

/// Срок переключения ветки: большой проект и файлы LFS пишутся на диск долго, а прерванный переход
/// оставил бы часть файлов от одной ветки, часть от другой.
const CHECKOUT_TIMEOUT: Duration = Duration::from_secs(3600);

/// Токен узла запроса; `gitlab` - узел из настроек. Открытый проект виден и без токена, поэтому
/// отказ связки ключей уходит только в журнал.
fn request_token(request: &MergeRequest, gitlab: &str) -> Option<String> {
    let token = tokens::token(&request.host, request.host == gitlab);

    token
        .inspect_err(|error| {
            log!(
                "токен узла {} не прочитан: {}",
                request.host,
                error.full_text()
            )
        })
        .ok()
        .flatten()
}

impl System for RealSystem {
    fn list_dir(&self, dir: &Path) -> io::Result<Vec<DiskEntry>> {
        file_ops::read(dir)
    }

    fn now(&self) -> Instant {
        #[cfg(feature = "measure")]
        return Instant::now()
            + *self
                .clock_shift
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
        #[cfg(not(feature = "measure"))]
        Instant::now()
    }

    fn app_version(&self) -> AppVersion {
        AppVersion::current()
    }

    fn ui_language(&self) -> UiLanguage {
        platform::ui_language()
    }

    fn stamp(&self, path: &Path) -> io::Result<Option<FileStamp>> {
        store::stamp(path)
    }

    fn read(&self, path: &Path, encoding: Option<FileEncoding>) -> io::Result<(Buffer, FileStamp)> {
        store::read(path, encoding)
    }

    fn editorconfig(&self, path: &Path) -> IndentationLayer {
        pepe_lib::config::editorconfig::indentation(path)
    }

    fn is_read_only(&self, path: &Path) -> bool {
        pepe_lib::platform::is_read_only(path)
    }

    fn create(&self, path: &Path, text: &str) -> io::Result<()> {
        pepe_lib::editor::tabs::create(path, text)
    }

    fn write(
        &self,
        snapshot: &Snapshot,
        overwrite_read_only: bool,
        expected: Option<Option<FileStamp>>,
    ) -> Result<FileStamp, WriteError> {
        let backups = self.backups_dir();

        save::write(snapshot, overwrite_read_only, expected, backups.as_deref())
    }

    fn read_settings(&self, file: &Path) -> io::Result<String> {
        settings::read(file)
    }

    fn write_settings(&self, write: &SettingsWrite) -> Result<String, Failure> {
        save::write_settings(write, self.backups_dir().as_deref())
    }

    fn rescue(&self, root: &Path, text: &Snapshot, history: Option<&EditHistory>) -> bool {
        store::rescue(self.state.as_deref(), &self.copies, root, (text, history))
    }

    fn forget_own_rescued(&self, path: &Path, revision: u64) {
        store::lock(&self.copies).forget(path, revision);
    }

    fn rescued_files(&self, root: &Path) -> RescuedFiles {
        store::rescued_files(self.state.as_deref(), root)
    }

    fn forget_rescued(&self, copies: &[PathBuf]) {
        copies.iter().for_each(|copy| remove_copy(copy));
    }

    fn journal(&self) -> Option<PathBuf> {
        self.state.as_ref().map(|state| state.join(log::FILE_NAME))
    }

    fn read_state(&self, name: &Path) -> Result<Option<Vec<u8>>, Failure> {
        store::read_state(self.state.as_deref(), name)
    }

    fn write_state(&self, files: &[(PathBuf, Vec<u8>)]) -> bool {
        store::write_state(self.state.as_deref(), files)
    }

    fn update_state(&self, name: &Path, change: &dyn Fn(&[u8]) -> Vec<u8>) -> bool {
        store::update_state(self.state.as_deref(), name, change)
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn home(&self) -> Option<PathBuf> {
        platform::home()
    }

    fn choose_folder(&self) -> Result<Option<PathBuf>, Failure> {
        platform::choose_folder()
    }

    fn choose_save_path(&self, dialog: &SaveDialog) -> Result<Option<PathBuf>, Failure> {
        platform::choose_save_path(dialog)
    }

    fn choose_program(&self, program: &str) -> Result<Option<PathBuf>, Failure> {
        platform::choose_program(program)
    }

    fn highlight(
        &self,
        request: &HighlightRequest,
        install_number: u64,
        is_background: bool,
    ) -> Result<ParseResult, Failure> {
        GRAMMAR_POOL.parse(request, install_number, is_background)
    }

    fn copy(&self, text: ClipboardText) {
        self.lock_clipboard().copy(text);
    }

    fn paste(&self) -> ClipboardReadFn {
        self.lock_clipboard().paste()
    }

    fn list_project_files(
        &self,
        root: &Path,
        scope: &SearchScope,
        is_needed: &dyn Fn() -> bool,
    ) -> Result<ProjectFiles, Failure> {
        project_files(root, scope, &|| !is_needed())
    }

    fn search_project(
        &self,
        query: &ProjectQuery,
        is_needed: &(dyn Fn() -> bool + Sync),
    ) -> ProjectMatches {
        project::search_project(query, is_needed)
    }

    fn has_matches(&self, path: &Path, replacement: &Replacement) -> bool {
        project::has_matches(path, replacement)
    }

    fn replace_in_file(&self, path: &Path, replacement: &Replacement) -> Result<usize, Failure> {
        project::replace_in_file(path, replacement, self.backups_dir().as_deref(), || {})
    }

    fn watch(&self, root: PathBuf, sender: SubscriptionSender<WatchEvent>) {
        self.watcher.watch(root, sender);
    }

    fn start_server(&self, start: ServerStart, sender: SubscriptionSender<ServerEvent>) {
        self.servers.start_server(start, sender);
    }

    fn notify_server(&self, server: SubscriptionId, notice: DocumentNotice) {
        self.servers.notify_server(server, notice);
    }

    fn ask_server(
        &self,
        server: SubscriptionId,
        method: &'static str,
        params: Value,
        reply: PendingReply<Result<Value, Failure>>,
    ) {
        self.servers.ask(server, (method, params), reply);
    }

    fn cancel_request(&self, server: SubscriptionId, request: RequestId) {
        self.servers.cancel_request(server, request);
    }

    fn find_or_install_server(
        &self,
        entry: &ServerEntry,
        root: &Path,
        is_needed: &dyn Fn() -> bool,
    ) -> Result<Vec<OsString>, Failure> {
        registry::find_or_install(entry, root, is_needed)
    }

    fn check_environment(&self, git_lfs: &str, servers: &[ServerEntry]) -> Vec<Requirement> {
        let data = platform::data().unwrap_or_default();

        environment::check_environment(
            git_lfs,
            servers,
            find_program,
            platform::is_executable,
            Path::is_file,
            grammars::available,
            &data,
        )
    }

    fn grammar_faults(&self) -> Vec<GrammarFault> {
        grammars::faults()
    }

    fn restore_grammars(&self) -> Result<(), Failure> {
        grammars::restore()
    }

    fn install(&self, installable: Installable) -> InstallResult {
        requirements::install(installable)
    }

    fn open_url(&self, address: &str) -> Result<(), Failure> {
        if !is_web_address(address) {
            return Err(Phrase::LinkRefused(shown(address)).into());
        }

        platform::open(OsStr::new(address), UiText::LinkNotOpened)
    }

    fn picture(&self, path: &Path) -> Result<Picture, Failure> {
        viewers::picture::open(path)
    }

    fn video_preview(&self, path: &Path) -> Result<(Picture, String), Failure> {
        viewers::video::open(path)
    }

    fn archive(
        &self,
        path: &Path,
        format: Format,
        is_needed: &dyn Fn() -> bool,
    ) -> (Result<ArchiveContents, Failure>, String) {
        (
            archive::list(path, format, is_needed),
            archive::target_name(path),
        )
    }

    fn unpack(&self, path: &Path, format: Format) -> (Result<UnpackedArchive, Failure>, String) {
        let target = archive::target(path);
        let result = archive::extract(path, format, &target);
        let result = result.map(|skipped_count| UnpackedArchive {
            target,
            skipped_count,
        });

        (result, archive::target_name(path))
    }

    fn open_externally(&self, path: &Path) -> Result<(), Failure> {
        platform::open(path.as_os_str(), UiText::FileNotOpened)
    }

    fn git(&self, dir: &Path, args: &GitArgs, limit: Duration) -> Result<GitOutput, Failure> {
        git::ask(dir, args, limit)
    }

    fn git_refusal(&self) -> Option<Failure> {
        git::version_refusal()
    }

    fn git_for_user(
        &self,
        dir: &Path,
        args: &GitArgs,
        observer: &Observer,
    ) -> Result<UserResult, Failure> {
        user_command::run_for_user(dir, args, USER_TIMEOUT, observer)
    }

    fn git_object(&self, dir: &Path, object: &ObjectRef) -> Result<Object, Failure> {
        self.git_objects.read(dir, object, LOCAL_TIMEOUT)
    }

    fn lfs_pointers(&self, dir: &Path) -> Vec<PathBuf> {
        let names = pepe_lib::vcs::lfs::pointers_in(dir);

        names.into_iter().map(|name| dir.join(name)).collect()
    }

    fn working_tree(&self, toplevel: &Path, git_dir: &Path) -> Result<String, Failure> {
        pepe_lib::vcs::points::write_working_tree(toplevel, git_dir)
    }

    fn release_index(&self, toplevel: &Path, git_dir: &Path) -> Result<(), Failure> {
        pepe_lib::vcs::unfinished_update::release_index(toplevel, git_dir)
    }

    fn make_point(
        &self,
        toplevel: &Path,
        git_dir: &Path,
        reason: &str,
        observer: &Observer,
    ) -> Result<Option<SavedPoint>, Failure> {
        pepe_lib::vcs::points::make(toplevel, git_dir, reason, observer.is_needed)
    }

    fn line_counts(&self, root: &Path, paths: &[RepoPath]) -> Vec<usize> {
        status::line_counts(root, paths)
    }

    fn checkout(&self, root: &Path, name: &str, remote: Option<&str>) -> Result<(), Failure> {
        let command = match remote {
            Some(remote) => commands::track_branch(&RemoteBranch::new(remote, name)),
            None => commands::switch_branch(name),
        };

        user_command::call(root, &command, CHECKOUT_TIMEOUT).map(drop)
    }

    fn request_info(
        &self,
        request: &MergeRequest,
        gitlab: &str,
        on_asked: &dyn Fn(),
    ) -> Result<Option<RequestInfo>, InfoRefusal> {
        let token = request_token(request, gitlab);
        if token.is_some() {
            on_asked();
        }

        merge_requests::ask_info(request, token.as_deref())
    }

    fn is_request_closed(
        &self,
        request: &MergeRequest,
        gitlab: &str,
    ) -> Result<Option<bool>, InfoRefusal> {
        merge_requests::ask_closed(request, request_token(request, gitlab).as_deref())
    }

    fn request_head(
        &self,
        root: Option<&Path>,
        request: &MergeRequest,
        gitlab: &str,
    ) -> Result<RequestHead, InfoRefusal> {
        merge_requests::ask_head(root, request, request_token(request, gitlab).as_deref())
    }

    fn prepare_request(
        &self,
        root: Option<&Path>,
        request: &MergeRequest,
        info: Option<RequestInfo>,
    ) -> Result<PreparedRequest, Failure> {
        merge_requests::prepare(root, request, info)
    }

    fn refresh_request(
        &self,
        places: (&Path, &Path),
        request: &MergeRequest,
        info: Option<RequestInfo>,
        copy: &ReviewCopy,
    ) -> Result<PreparedRequest, Failure> {
        merge_requests::refresh(places, request, info, copy)
    }

    fn check_dependencies(
        &self,
        copy: &ReviewCopy,
        request: &PreparedRequest,
        project: &Path,
    ) -> Result<(), Failure> {
        copy.check_dependencies(request, project)
    }

    fn lay_out_request(
        &self,
        request: &PreparedRequest,
        project: &Path,
        current: Option<Arc<ReviewCopy>>,
    ) -> Result<Arc<ReviewCopy>, Failure> {
        review_copies::lay_out(request, project, current)
    }

    fn open_window(&self, root: &Path) -> Result<(), Failure> {
        // Берём команду, которой запущено это окно: путь к собственному файлу после пересборки уже
        // не действует.
        let program = env::args_os().next().unwrap_or_default();
        let mut command = process::command(program);
        command.arg(root);
        log::pass_debug(&mut command);
        let process_log = ProcessLog::start(&command);
        let status = command.spawn().and_then(|mut window| window.wait());
        if let Some(process_log) = process_log {
            match &status {
                Ok(status) => process_log.exited(*status),
                Err(error) => process_log.failed(&error.to_string()),
            }
        }

        match status {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(Failure::new(UiText::SecondWindowFailed, status)),
            Err(error) => Err(Failure::from(error).of(UiText::WindowNotOpened)),
        }
    }

    fn format(&self, job: &FormatJob) -> Result<String, FormatError> {
        format::format(job, &platform::home().unwrap_or_default())
    }

    fn project_code(&self, job: &FormatJob) -> Option<ProjectCode> {
        format::project_code(job, &platform::home().unwrap_or_default())
    }

    fn run_checks(&self, job: CheckJob, is_needed: &dyn Fn() -> bool) -> CheckResults {
        checks::inspect_job(job, is_needed)
    }

    fn preview(&self, path: &Path, text: &str, mut images: Images) -> (PreviewContent, Images) {
        let preview = preview::parse(path, text, &mut images);

        (preview, images)
    }

    fn markdown_page(&self, path: &Path) -> Result<Arc<Vec<Block>>, Failure> {
        viewers::markdown_page::open(path)
    }

    fn pdf(&self, path: &Path) -> Result<(Document, Vec<(f32, f32)>), Failure> {
        Document::open(path)
    }

    fn page(&self, document: &Document, page: usize, width: usize) -> Option<Picture> {
        document.page(page, width)
    }

    fn github_status(&self) -> GithubStatus {
        connections::github_status()
    }

    fn gitlab_status(&self, host: &str, is_configured: bool) -> GitlabStatus {
        connections::gitlab_status(host, is_configured)
    }

    fn save_token(&self, host: &str, token: &str) -> Result<(), Failure> {
        tokens::save_token(host, token)
    }

    fn changelog(&self) -> &'static str {
        changelog::CHANGELOG
    }

    fn local_time(&self) -> Option<LocalTime> {
        LocalTime::now()
    }

    fn update_setup(&self) -> UpdateSetup {
        UpdateSetup {
            is_configured: Source::of_releases().is_configured(),
            versions: Installation::of_running_program()
                .map(|installation| installation.versions().to_owned()),
        }
    }

    fn linked_version(&self) -> Option<Version> {
        Installation::of_running_program()?.linked_version()
    }

    fn fetch_description(&self) -> Result<SignedDescription, UpdateError> {
        Source::of_releases().fetch(&find_program)
    }

    fn open_description(&self, signed: &SignedDescription) -> Result<Description, UpdateError> {
        Source::of_releases().open(signed)
    }

    fn download_update(
        &self,
        description: &Description,
        report: &dyn Fn(usize),
        is_needed: &dyn Fn() -> bool,
    ) -> Result<PathBuf, UpdateError> {
        let installation = Installation::of_running_program().ok_or(UpdateError::NotInstalled)?;
        let report = |size: u64| report(size as usize);

        installation.download(description, &find_program, &report, is_needed)
    }

    fn install_update(&self, version: &Version, archive: &Path) -> Result<(), UpdateError> {
        Installation::of_running_program()
            .ok_or(UpdateError::NotInstalled)?
            .install(version, archive)
    }

    fn write_markdown_page(&self, name: &str, text: &str) -> Result<PathBuf, Failure> {
        store::write_markdown_page(self.state.as_deref(), name, text)
    }

    fn stop_subscription(&self, id: SubscriptionId) {
        self.watcher.stop(id);
        self.servers.stop(id);
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::process::CommandExt, path::Path, process::Command, sync::Arc};

    use pepe_core::Buffer;
    use pepe_lib::{
        infra::util::{TempDir, write_program},
        platform::shell::quoted,
    };

    use super::*;
    use crate::system::Language;
    use pepe_lib::vcs::test_repository::git_line;

    /// Вторая система не готовит грамматики заново.
    #[test]
    fn prepared_grammars_are_used_again() {
        let text = Buffer::without_text(Path::new("a.rs")).snapshot();
        let request = HighlightRequest {
            languages: Language::Rust.into(),
            text,
            previous: None,
        };
        // Набор свой: общим в это же время пользуются другие тесты.
        let pool = GrammarPool::default();
        for _ in 0..2 {
            pool.parse(&request, 0, false).unwrap();
        }
        assert_eq!(pool.created_count(), 1);
    }

    fn system() -> RealSystem {
        RealSystem::new(None, Arc::new(|| {}))
    }

    /// Загруженная ветка сервера становится местной и следит за своей.
    #[test]
    fn branch_of_the_server_becomes_a_tracking_one() {
        let directory = TempDir::new("checkout-remote");
        let (server, project) = (directory.join("server"), directory.join("project"));
        fs::create_dir(&server).unwrap();
        fs::write(server.join("a.txt"), "main\n").unwrap();
        pepe_replay::init_git(&server);
        let git = |root: &Path, arguments: &[&str]| git_line(root, arguments);
        let clone = ["clone", "-q", "-o", "upstream", "server", "project"];
        git(&directory, &clone);
        git(&server, &["checkout", "-q", "-b", "feature/far"]);
        fs::write(server.join("a.txt"), "far\n").unwrap();
        git(&server, &["commit", "-qam", "far"]);
        let read = || fs::read_to_string(project.join("a.txt")).unwrap();

        let system = system();
        assert!(system.checkout(&project, "feature/far", None).is_err());
        assert_eq!(read(), "main\n");
        let branch = RemoteBranch::new("upstream", "feature/far");
        git(&project, &["fetch", "-q", "upstream", &branch.refspec()]);
        system
            .checkout(&project, "feature/far", Some("upstream"))
            .unwrap();
        assert_eq!(read(), "far\n");
        let head = ["rev-parse", "--abbrev-ref", "HEAD"];
        let upstream = ["rev-parse", "--abbrev-ref", "@{upstream}"];
        assert_eq!(git(&project, &head), "feature/far");
        assert_eq!(git(&project, &upstream), "upstream/feature/far");
        system.checkout(&project, "main", None).unwrap();
        assert_eq!(
            (git(&project, &head).as_str(), &*read()),
            ("main", "main\n")
        );
        assert!(
            system
                .checkout(&project, "missing", Some("upstream"))
                .is_err()
        );
        assert_eq!(git(&project, &head), "main");
    }

    /// Ветки из устаревшего списка уже нет, а файл с её именем есть: переход отказывает, а не
    /// возвращает файл из индекса.
    #[test]
    fn checkout_of_a_missing_branch_spares_the_file_of_its_name() {
        let project = TempDir::new("checkout-file");
        let run = |arguments: &[&str]| git_line(&project, arguments);
        run(&["init", "-q", "-b", "main"]);
        fs::write(project.join("docs"), "записано\n").unwrap();
        run(&["add", "-A"]);
        run(&["commit", "-q", "-m", "начало"]);
        fs::write(project.join("docs"), "правка\n").unwrap();
        let system = RealSystem::new(None, Arc::new(|| {}));
        assert!(system.checkout(&project, "docs", None).is_err());
        assert_eq!(
            fs::read_to_string(project.join("docs")).unwrap(),
            "правка\n"
        );
    }

    #[test]
    fn only_sites_and_mail_are_opened_by_the_system() {
        for address in ["https://a.b", "HTTP://a.b/c", "mailto:a@b.c"] {
            assert!(is_web_address(address), "{address}");
        }
        let system = RealSystem::new(None, Arc::new(|| {}));
        for address in [
            "file:///tmp/x.desktop",
            "/tmp/x",
            "x.md",
            "javascript:1",
            "",
        ] {
            let error = system.open_url(address).unwrap_err();
            assert!(error.to_string().contains(address), "{error}");
        }
    }

    /// Открыть нечем: отказ говорит о том, что открывали, - о файле или о ссылке.
    #[test]
    fn refusal_to_open_names_what_was_opened() {
        const IS_CHILD: &str = "PEPE_TEST_NO_OPENER";
        let name = "system::real_system::tests::refusal_to_open_names_what_was_opened";
        if env::var_os(IS_CHILD).is_none() {
            let output = Command::new(env::current_exe().unwrap())
                .args(["--exact", name])
                .env(IS_CHILD, "1")
                .env("PATH", "/нет")
                .output()
                .unwrap();
            let words = String::from_utf8_lossy(&output.stdout);
            assert!(words.contains("1 passed"), "{output:?}");
            return;
        }
        let system = system();
        let file = system.open_externally(Path::new("/видео.mp4"));
        let link = system.open_url("https://example.com");
        for (result, expected) in [(file, UiText::FileNotOpened), (link, UiText::LinkNotOpened)] {
            let error = result.unwrap_err().to_string();
            assert!(error.contains(pepe_ui::text::t(expected)), "{error}");
        }
    }

    /// Новое окно открывает та же команда, которой запущено это: тест запускает себя ещё раз под
    /// именем сценария оболочки, а тот записывает, с чем его позвали.
    #[test]
    fn new_window_is_started_by_the_command_of_this_one() {
        const DIRECTORY: &str = "PEPE_TEST_WINDOW";
        let name = "system::real_system::tests::new_window_is_started_by_the_command_of_this_one";
        let Some(directory) = env::var_os(DIRECTORY) else {
            let directory = TempDir::new("open-window");
            let output = Command::new(env::current_exe().unwrap())
                .arg0(directory.join("pepe"))
                .args(["--exact", name])
                .env(DIRECTORY, &*directory)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            // Теста с таким именем могло не найтись: тогда запуск успешен, но команду не звали.
            assert!(directory.join("called").exists(), "{output:?}");
            return;
        };
        let directory = Path::new(&directory);
        let (command, called) = (directory.join("pepe"), directory.join("called"));
        let write_command = |code: usize| {
            // В пути временного каталога бывают пробелы.
            let called = quoted(called.to_str().unwrap());
            let script = format!("printf '%s|' \"$@\" > {called}\nexit {code}");
            write_program(&command, &script);
        };
        let open = || {
            let result = system().open_window(Path::new("/проект"));

            (result, fs::read_to_string(&called).unwrap_or_default())
        };
        assert!(open().0.is_err(), "команды нет");
        write_command(0);
        assert_eq!(open(), (Ok(()), "/проект|".into()));
        write_command(3);
        let error = open().0.unwrap_err();
        assert!(error.full_text().contains('3'), "{error:?}");
    }
}
