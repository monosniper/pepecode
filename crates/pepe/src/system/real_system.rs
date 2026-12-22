//! Настоящая система: часы, диск, слежка и процессы этой машины.

use std::{
    env,
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    process::Command,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use pepe_core::{Buffer, DiskEntry, FileEncoding, Snapshot};
use pepe_lib::{
    diag::checks,
    files::{SystemTrash, Trash, disk::save, file_ops},
    infra::{clipboard::ClipboardHandle, process},
    lang::grammars,
    lsp::registry::{self, ServerEntry},
    platform::{self, environment, requirements},
    search::files::project_files,
    vcs::{
        branch_review::{self, GIT_NETWORK_TIMEOUT},
        git,
    },
    viewers::{
        self,
        archive::{self, ArchiveContents, Format},
        pdf::Document,
        preview::{self, PreviewContent},
        preview_images::Images,
    },
};
use pepe_ui::{picture::Picture, text::Phrase};
use serde_json::Value;

use super::{
    ChatEvent, ChatStart, CheckJob, CheckResults, ClipboardReadFn, ClipboardText, DocumentNotice,
    FileStamp, GrammarPool, HighlightRequest, InstallResult, Installable, ParseResult,
    PreparedReview, ProjectMatches, ProjectQuery, Replacement, Requirement, RescuedFile,
    ReviewTarget, ServerEvent, ServerStart, System, WakeFn, WatchEvent, WriteError,
    chat_processes::{self, ChatProcesses},
    clipboard::SystemClipboard,
    folder_watcher::FolderWatcher,
    project,
    server_processes::ServerProcesses,
    store,
};
use crate::exec::work::{PendingReply, RequestId, SubscriptionId, SubscriptionSender};

/// Грамматики общие у процесса, как библиотеки, из которых они загружены: каждая готовится один
/// раз за запуск, а не у каждой системы.
static GRAMMAR_POOL: LazyLock<GrammarPool> = LazyLock::new(GrammarPool::default);

pub struct RealSystem {
    /// Каталог состояния.
    state: Option<PathBuf>,
    watcher: FolderWatcher,
    servers: ServerProcesses,
    chats: ChatProcesses,
    system_clipboard: Mutex<SystemClipboard>,
}

impl RealSystem {
    pub fn new(state: Option<PathBuf>, wake: WakeFn) -> Self {
        RealSystem {
            state,
            watcher: FolderWatcher::new(wake.clone()),
            servers: ServerProcesses::new(wake.clone()),
            chats: ChatProcesses::new(wake),
            system_clipboard: Mutex::default(),
        }
    }

    /// Ядро потеряло часть событий слежки.
    #[cfg(test)]
    pub(super) fn report_lost_events(&self) {
        self.watcher.report_lost_events();
    }

    fn lock_clipboard(&self) -> MutexGuard<'_, SystemClipboard> {
        self.system_clipboard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Буфер обмена для окна: дисплей и остановка.
    pub(super) fn clipboard(&self) -> ClipboardHandle {
        self.lock_clipboard().link()
    }

    /// Окно, каким его закрыли.
    pub(super) fn saved_window(&self) -> Option<store::SavedWindow> {
        store::saved_window(self.state.as_deref())
    }

    /// Окно закрыто: процессы редактора не переживают.
    pub fn close(&self) {
        self.servers.close();
        self.chats.close();
    }
}

impl Trash for RealSystem {
    fn trash(&self, path: &Path) -> Result<Option<OsString>, String> {
        SystemTrash.trash(path)
    }

    fn restore(&self, id: &OsStr) -> Result<(), String> {
        SystemTrash.restore(id)
    }
}

impl System for RealSystem {
    fn list_dir(&self, dir: &Path) -> io::Result<Vec<DiskEntry>> {
        file_ops::read(dir)
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn stamp(&self, path: &Path) -> io::Result<Option<FileStamp>> {
        store::stamp(path)
    }

    fn read(&self, path: &Path, wanted: Option<FileEncoding>) -> io::Result<(Buffer, FileStamp)> {
        store::read(path, wanted)
    }

    fn create(&self, path: &Path, text: &str) -> io::Result<()> {
        pepe_lib::editor::tabs::create(path, text)
    }

    fn write(
        &self,
        snapshot: &Snapshot,
        overwrite_read_only: bool,
    ) -> Result<FileStamp, WriteError> {
        save::write(snapshot, overwrite_read_only)
    }

    fn write_settings(
        &self,
        file: &Path,
        values: &[(String, Option<String>)],
    ) -> Result<String, String> {
        save::write_settings(file, values)
    }

    fn rescue(&self, root: &Path, text: &Snapshot) {
        store::rescue(self.state.as_deref(), root, text);
    }

    fn rescued(&self, root: &Path) -> Vec<RescuedFile> {
        store::rescued(self.state.as_deref(), root)
    }

    fn forget_rescued(&self, root: &Path, files: &[RescuedFile]) {
        store::forget_rescued(self.state.as_deref(), root, files);
    }

    fn read_state(&self, name: &Path) -> Option<Vec<u8>> {
        store::read_state(self.state.as_deref(), name)
    }

    fn write_state(&self, files: &[(PathBuf, Vec<u8>)]) {
        store::write_state(self.state.as_deref(), files);
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn home(&self) -> Option<PathBuf> {
        platform::home()
    }

    fn choose_folder(&self) -> Option<PathBuf> {
        platform::choose_folder()
    }

    fn highlight(&self, request: &HighlightRequest, installed: u64) -> Result<ParseResult, String> {
        GRAMMAR_POOL.parse(request, installed)
    }

    fn copy(&self, clip: ClipboardText) {
        self.lock_clipboard().copy(clip);
    }

    fn paste(&self) -> ClipboardReadFn {
        self.lock_clipboard().paste()
    }

    fn list_project_files(&self, root: &Path, still: &dyn Fn() -> bool) -> (Vec<PathBuf>, bool) {
        project_files(root, &|| !still())
    }

    fn search_project(
        &self,
        grep: &ProjectQuery,
        still: &(dyn Fn() -> bool + Sync),
    ) -> ProjectMatches {
        project::search_project(grep, still)
    }

    fn has_matches(&self, path: &Path, swap: &Replacement) -> bool {
        project::has_matches(path, swap)
    }

    fn replace_in_file(&self, path: &Path, swap: &Replacement) -> Result<usize, String> {
        project::replace_in_file(path, swap, || {})
    }

    fn watch(&self, root: PathBuf, feed: SubscriptionSender<WatchEvent>) {
        self.watcher.watch(root, feed);
    }

    fn start_server(&self, start: ServerStart, feed: SubscriptionSender<ServerEvent>) {
        self.servers.start_server(start, feed);
    }

    fn notify_server(&self, server: SubscriptionId, note: DocumentNotice) {
        self.servers.notify_server(server, note);
    }

    fn ask_server(
        &self,
        server: SubscriptionId,
        method: &'static str,
        params: Value,
        answer: PendingReply<Result<Value, String>>,
    ) {
        self.servers.ask(server, (method, params), answer);
    }

    fn cancel_request(&self, server: SubscriptionId, request: RequestId) {
        self.servers.cancel_request(server, request);
    }

    fn create_transcript(&self, home: &Path, title: &str) -> Result<PathBuf, String> {
        chat_processes::create_transcript(home, title)
    }

    fn start_chat(&self, start: ChatStart, feed: SubscriptionSender<ChatEvent>) {
        self.chats.start_chat(start, feed);
    }

    fn send_to_chat(&self, chat: SubscriptionId, text: &str) {
        self.chats.say(chat, text);
    }

    fn answer_permission(&self, chat: SubscriptionId, id: &str, input: Option<Value>) {
        self.chats.permit(chat, id, input);
    }

    fn saved_chats(&self, home: &Path) -> Vec<(PathBuf, String)> {
        chat_processes::saved_chats(home)
    }

    fn find_or_install_server(&self, entry: &ServerEntry) -> Result<Vec<OsString>, String> {
        registry::find_or_install(entry)
    }

    fn check_environment(&self, claude: &str, servers: &[ServerEntry]) -> Vec<Requirement> {
        let home = platform::home().unwrap_or_default();
        let data = platform::data().unwrap_or_default();
        let style = |name: &str| process::tool(name, &home);
        let has = |path: &Path| path.is_file();

        environment::check_environment(claude, servers, style, has, grammars::available, &data)
    }

    fn install(&self, missing: Installable) -> InstallResult {
        requirements::install(missing)
    }

    fn open_url(&self, address: &str) -> Result<(), String> {
        platform::open(OsStr::new(address))
    }

    fn picture(&self, path: &Path) -> Result<Picture, String> {
        viewers::picture::open(path)
    }

    fn video_preview(&self, path: &Path) -> Result<(Picture, String), String> {
        viewers::video::open(path)
    }

    fn archive(&self, path: &Path, format: Format) -> (Result<ArchiveContents, String>, String) {
        (archive::list(path, format), archive::target_name(path))
    }

    fn unpack(&self, path: &Path, format: Format) -> (Result<PathBuf, String>, String) {
        let target = archive::target(path);
        let done = archive::extract(path, format, &target).map(|()| target);

        (done, archive::target_name(path))
    }

    fn open_externally(&self, path: &Path) -> Result<(), String> {
        platform::open(path.as_os_str())
    }

    fn git(&self, dir: &Path, arguments: &[&str], limit: Duration) -> Result<String, String> {
        git::run(dir, arguments, limit)
    }

    fn checkout(&self, root: &Path, name: &str, remote: bool) -> Result<(), String> {
        let run = |arguments: &[&str]| git::run_for_user(root, arguments, GIT_NETWORK_TIMEOUT);
        let tracked = format!("origin/{name}");
        let done = match remote {
            true => {
                let reference = format!("+refs/heads/{name}:refs/remotes/origin/{name}");

                run(&["fetch", "--no-tags", "origin", &reference])
                    .and_then(|_| run(&["checkout", "-b", name, "--track", &tracked]))
            }
            false => run(&["checkout", name]),
        };

        done.map(drop)
    }

    fn prepare_review(
        &self,
        root: Option<&Path>,
        target: &ReviewTarget,
        step: &dyn Fn(usize),
    ) -> PreparedReview {
        branch_review::prepare(root, target, step)
    }

    fn open_window(
        &self,
        root: &Path,
        base: Option<&str>,
        label: Option<&str>,
    ) -> Result<(), String> {
        // Команда - из запуска этого окна: путь к своему файлу пропадает после пересборки.
        let command = env::args_os().next().unwrap_or_default();
        // Подпись - третьим аргументом: без ревизии она встала бы на её место.
        let label = label.filter(|_| base.is_some());
        let run = Command::new(command)
            .arg(root)
            .args(base)
            .args(label)
            .spawn();

        match run.and_then(|mut window| window.wait()) {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(Phrase::SecondWindowFailed(&status).to_string()),
            Err(error) => Err(Phrase::WindowNotOpened(&error).to_string()),
        }
    }

    fn run_checks(&self, job: CheckJob) -> CheckResults {
        checks::inspect_job(job)
    }

    fn preview(&self, path: &Path, text: &str, mut images: Images) -> (PreviewContent, Images) {
        let preview = preview::parse(path, text, &mut images);

        (preview, images)
    }

    fn pdf(&self, path: &Path) -> Result<(Document, Vec<(f32, f32)>), String> {
        Document::open(path)
    }

    fn page(&self, document: &Document, page: usize, width: usize) -> Option<Picture> {
        document.page(page, width)
    }

    fn connections_report(&self, root: Option<&Path>, gitlab: &str) -> String {
        pepe_lib::vcs::connections::connectors(root, gitlab)
    }

    fn stop_subscription(&self, id: SubscriptionId) {
        self.watcher.stop(id);
        self.servers.stop(id);
        self.chats.stop(id);
    }
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::Arc};

    use pepe_core::Buffer;

    use super::*;
    use crate::system::Language;

    /// Вторая система не готовит грамматики заново.
    #[test]
    fn real_systems_share_prepared_grammars() {
        let text = Buffer::without_text(Path::new("a.rs")).snapshot();
        let request = HighlightRequest {
            language: Language::Rust,
            text,
        };
        let wake: WakeFn = Arc::new(|| {});
        for _ in 0..2 {
            RealSystem::new(None, wake.clone())
                .highlight(&request, 0)
                .unwrap();
        }
        assert_eq!(GRAMMAR_POOL.created_count(), 1);
    }
}
