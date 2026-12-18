//! Настоящий край: часы, диск, слежка и процессы этой машины.

use std::{
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Instant,
};

use pepe_core::{Buffer, Encoding, Entry, Snapshot};
use pepe_lib::{
    files::{Bin, SystemBin, disk::save, file_ops},
    infra::{clipboard::Link, process},
    lsp::registry::{self, Entry as Served},
    platform::{self, environment, needs},
    search::files::listed,
};
use pepe_ui::text::Phrase;
use serde_json::Value;

use super::{
    Clip, DiskStamp, Grep, Grepped, Highlighting, Installed, Missing, Note, ParseResult, Pasting,
    Request, Requirement, RescuedFile, ServerSignal, Start, Swap, Wake, Watched, World,
    board::Board, project, serve::Serving, store, watch::Watching,
};
use crate::exec::work::{Feed, Later, RequestId, SubId};

pub struct Edge {
    /// Каталог состояния.
    state: Option<PathBuf>,
    highlighting: Highlighting,
    watching: Watching,
    serving: Serving,
    board: Mutex<Board>,
}

impl Edge {
    pub fn new(state: Option<PathBuf>, wake: Wake) -> Self {
        Edge {
            state,
            highlighting: Highlighting::default(),
            watching: Watching::new(wake.clone()),
            serving: Serving::new(wake),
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

    fn forget_rescued(&self, root: &Path, paths: Option<&[PathBuf]>) {
        store::forget_rescued(self.state.as_deref(), root, paths);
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

    fn launch(&self, root: &Path) -> Result<(), String> {
        // Команда - из запуска этого окна: путь к своему файлу пропадает после пересборки.
        let command = std::env::args_os().next().unwrap_or_default();
        let run = std::process::Command::new(command).arg(root).spawn();
        match run.and_then(|mut window| window.wait()) {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(Phrase::SecondWindowFailed(&status).to_string()),
            Err(error) => Err(Phrase::WindowNotOpened(&error).to_string()),
        }
    }

    fn highlight(&self, request: &Request, installed: u64) -> Result<ParseResult, String> {
        self.highlighting.parse(request, installed)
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

    fn provide(&self, entry: &Served) -> Result<Vec<OsString>, String> {
        registry::provide(entry)
    }

    fn survey(&self, claude: &str, servers: &[Served]) -> Vec<Requirement> {
        let home = platform::home().unwrap_or_default();
        let data = platform::data().unwrap_or_default();
        let look = |name: &str| process::tool(name, &home);

        environment::check_environment(claude, servers, look, Path::is_file, &data)
    }

    fn install(&self, missing: Missing) -> Installed {
        needs::install(missing)
    }

    fn browse(&self, address: &str) -> Result<(), String> {
        platform::open(OsStr::new(address))
    }

    fn stop(&self, id: SubId) {
        self.watching.stop(id);
        self.serving.stop(id);
    }
}
