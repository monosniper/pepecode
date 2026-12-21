//! Настоящий край: часы, диск, слежка и процессы этой машины.

use std::{
    env,
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    process::Command,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use pepe_core::{Buffer, Encoding, Entry, Snapshot};
use pepe_lib::{
    diag::checks,
    files::{Bin, SystemBin, disk::save, file_ops},
    infra::{clipboard::Link, process},
    lsp::registry::{self, Entry as Served},
    platform::{self, environment, needs},
    search::files::listed,
    vcs::{
        branch_review::{self, NETWORK},
        git,
    },
    viewers::{
        self,
        archive::{self, Format, Listing},
        pdf::Document,
        preview::{self, Preview},
        preview_images::Images,
    },
};
use pepe_ui::{picture::Picture, text::Phrase};
use serde_json::Value;

use super::{
    ChatSignal, ChatStart, CheckResults, Clip, DiskStamp, Grep, Grepped, Highlighting, Installed,
    Job, Missing, Note, ParseResult, Pasting, Prepared, Request, Requirement, RescuedFile,
    ServerSignal, Start, Swap, Target, Wake, Watched, World,
    board::Board,
    chat::{self, Chatting},
    project,
    serve::Serving,
    store,
    watch::Watching,
};
use crate::exec::work::{Feed, Later, RequestId, SubId};

/// Грамматики общие у процесса, как библиотеки, из которых они загружены: каждая готовится один
/// раз за запуск, а не у каждого края.
static HIGHLIGHTING: LazyLock<Highlighting> = LazyLock::new(Highlighting::default);

pub struct Edge {
    /// Каталог состояния.
    state: Option<PathBuf>,
    watching: Watching,
    serving: Serving,
    chatting: Chatting,
    board: Mutex<Board>,
}

impl Edge {
    pub fn new(state: Option<PathBuf>, wake: Wake) -> Self {
        Edge {
            state,
            watching: Watching::new(wake.clone()),
            serving: Serving::new(wake.clone()),
            chatting: Chatting::new(wake),
            board: Mutex::default(),
        }
    }

    /// Ядро потеряло часть событий слежки.
    #[cfg(test)]
    pub(super) fn overflow(&self) {
        self.watching.overflow();
    }

    fn board(&self) -> MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Буфер обмена для окна: дисплей и остановка.
    pub(super) fn clipboard(&self) -> Link {
        self.board().link()
    }

    /// Окно, каким его закрыли.
    pub(super) fn kept_window(&self) -> Option<store::Kept> {
        store::kept_window(self.state.as_deref())
    }

    /// Окно закрыто: процессы редактора не переживают.
    pub fn close(&self) {
        self.serving.close();
        self.chatting.close();
    }
}

impl Bin for Edge {
    fn put(&self, path: &Path) -> Result<Option<OsString>, String> {
        SystemBin.put(path)
    }

    fn back(&self, id: &OsStr) -> Result<(), String> {
        SystemBin.back(id)
    }
}

impl World for Edge {
    fn list(&self, dir: &Path) -> io::Result<Vec<Entry>> {
        file_ops::read(dir)
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn stamp(&self, path: &Path) -> io::Result<Option<DiskStamp>> {
        store::stamp(path)
    }

    fn read(&self, path: &Path, wanted: Option<Encoding>) -> io::Result<(Buffer, DiskStamp)> {
        store::read(path, wanted)
    }

    fn create(&self, path: &Path, text: &str) -> io::Result<()> {
        pepe_lib::editor::tabs::create(path, text)
    }

    fn write(&self, snapshot: &Snapshot) -> io::Result<DiskStamp> {
        save::write(snapshot)
    }

    fn settings(&self, file: &Path, values: &[(String, Option<String>)]) -> Result<String, String> {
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

    fn recall(&self, name: &Path) -> Option<Vec<u8>> {
        store::recall(self.state.as_deref(), name)
    }

    fn keep(&self, files: &[(PathBuf, Vec<u8>)]) {
        store::keep(self.state.as_deref(), files);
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

    fn highlight(&self, request: &Request, installed: u64) -> Result<ParseResult, String> {
        HIGHLIGHTING.parse(request, installed)
    }

    fn copy(&self, clip: Clip) {
        self.board().copy(clip);
    }

    fn paste(&self) -> Pasting {
        self.board().paste()
    }

    fn files(&self, root: &Path, still: &dyn Fn() -> bool) -> (Vec<PathBuf>, bool) {
        listed(root, &|| !still())
    }

    fn grep(&self, grep: &Grep, still: &(dyn Fn() -> bool + Sync)) -> Grepped {
        project::grep(grep, still)
    }

    fn fits(&self, path: &Path, swap: &Swap) -> bool {
        project::fits(path, swap)
    }

    fn swap(&self, path: &Path, swap: &Swap) -> Result<usize, String> {
        project::swap(path, swap, || {})
    }

    fn watch(&self, root: PathBuf, feed: Feed<Watched>) {
        self.watching.watch(root, feed);
    }

    fn serve(&self, start: Start, feed: Feed<ServerSignal>) {
        self.serving.serve(start, feed);
    }

    fn note(&self, server: SubId, note: Note) {
        self.serving.note(server, note);
    }

    fn ask(
        &self,
        server: SubId,
        method: &'static str,
        params: Value,
        answer: Later<Result<Value, String>>,
    ) {
        self.serving.ask(server, (method, params), answer);
    }

    fn withdraw(&self, server: SubId, request: RequestId) {
        self.serving.withdraw(server, request);
    }

    fn script(&self, home: &Path, title: &str) -> Result<PathBuf, String> {
        chat::script(home, title)
    }

    fn chat(&self, start: ChatStart, feed: Feed<ChatSignal>) {
        self.chatting.chat(start, feed);
    }

    fn say(&self, chat: SubId, text: &str) {
        self.chatting.say(chat, text);
    }

    fn permit(&self, chat: SubId, id: &str, input: Option<Value>) {
        self.chatting.permit(chat, id, input);
    }

    fn chats(&self, home: &Path) -> Vec<(PathBuf, String)> {
        chat::saved(home)
    }

    fn provide(&self, entry: &Served) -> Result<Vec<OsString>, String> {
        registry::provide(entry)
    }

    fn survey(&self, claude: &str, servers: &[Served]) -> Vec<Requirement> {
        let home = platform::home().unwrap_or_default();
        let data = platform::data().unwrap_or_default();
        let look = |name: &str| process::tool(name, &home);
        // В тестах грамматики вкомпилированы (`grammars::load`): файлы их не нужны.
        let grammars = data.join("grammars");
        let has = |path: &Path| {
            path.is_file() || (cfg!(test) && path.parent() == Some(grammars.as_path()))
        };

        environment::check_environment(claude, servers, look, has, &data)
    }

    fn install(&self, missing: Missing) -> Installed {
        needs::install(missing)
    }

    fn browse(&self, address: &str) -> Result<(), String> {
        platform::open(OsStr::new(address))
    }

    fn picture(&self, path: &Path) -> Result<Picture, String> {
        viewers::picture::open(path)
    }

    fn video(&self, path: &Path) -> Result<(Picture, String), String> {
        viewers::video::open(path)
    }

    fn archive(&self, path: &Path, format: Format) -> (Result<Listing, String>, String) {
        (archive::list(path, format), archive::target_name(path))
    }

    fn unpack(&self, path: &Path, format: Format) -> (Result<PathBuf, String>, String) {
        let target = archive::target(path);
        let done = archive::extract(path, format, &target).map(|()| target);

        (done, archive::target_name(path))
    }

    fn play(&self, path: &Path) -> Result<(), String> {
        platform::open(path.as_os_str())
    }

    fn git(&self, dir: &Path, arguments: &[&str], limit: Duration) -> Result<String, String> {
        git::run(dir, arguments, limit)
    }

    fn checkout(&self, root: &Path, name: &str, remote: bool) -> Result<(), String> {
        let run = |arguments: &[&str]| process::call("git", arguments, Some(root), None, NETWORK);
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

    fn prepare(&self, root: Option<&Path>, target: &Target, step: &dyn Fn(usize)) -> Prepared {
        branch_review::prepare(root, target, step)
    }

    fn launch(&self, root: &Path, base: Option<&str>, label: Option<&str>) -> Result<(), String> {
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

    fn inspect(&self, job: Job) -> CheckResults {
        checks::inspect_job(job)
    }

    fn preview(&self, path: &Path, text: &str, mut images: Images) -> (Preview, Images) {
        let preview = preview::parse(path, text, &mut images);

        (preview, images)
    }

    fn pdf(&self, path: &Path) -> Result<(Document, Vec<(f32, f32)>), String> {
        Document::open(path)
    }

    fn page(&self, document: &Document, page: usize, width: usize) -> Option<Picture> {
        document.page(page, width)
    }

    fn connections(&self, root: Option<&Path>, gitlab: &str) -> String {
        pepe_lib::vcs::connections::connectors(root, gitlab)
    }

    fn stop(&self, id: SubId) {
        self.watching.stop(id);
        self.serving.stop(id);
        self.chatting.stop(id);
    }
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::Arc};

    use pepe_core::Buffer;

    use super::*;
    use crate::world::Language;

    /// Второй край не готовит грамматики заново.
    #[test]
    fn edges_share_prepared_grammars() {
        let text = Buffer::opaque(Path::new("a.rs")).snapshot();
        let request = Request {
            language: Language::Rust,
            text,
        };
        let wake: Wake = Arc::new(|| {});
        for _ in 0..2 {
            Edge::new(None, wake.clone())
                .highlight(&request, 0)
                .unwrap();
        }
        assert_eq!(HIGHLIGHTING.made(), 1);
    }
}
