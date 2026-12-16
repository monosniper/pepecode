//! Настоящий край: часы, диск, слежка и процессы этой машины.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Instant,
};

use pepe_core::{Buffer, Encoding, Snapshot};
use pepe_lib::{files::disk::save, infra::clipboard::Link};

use super::{
    Clip, DiskStamp, Highlighting, Language, Note, ParseResult, Pasting, Request, ServerReply,
    ServerSignal, Wake, Watched, World,
    board::Board,
    files,
    serve::{Locate, Serving, locate},
    watch::Watching,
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
        Edge::with(state, wake, locate)
    }

    /// Край, который ищет серверы языка через `locate`.
    pub(super) fn with(state: Option<PathBuf>, wake: Wake, locate: Locate) -> Self {
        Edge {
            state,
            highlighting: Highlighting::default(),
            watching: Watching::new(wake.clone()),
            serving: Serving::new(wake, locate),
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

    /// Окно закрыто: процессы редактора не переживают.
    pub fn close(&self) {
        self.serving.close();
    }
}

impl World for Edge {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn stamp(&self, path: &Path) -> io::Result<Option<DiskStamp>> {
        files::stamp(path)
    }

    fn read(&self, path: &Path, wanted: Option<Encoding>) -> io::Result<(Buffer, DiskStamp)> {
        files::read(path, wanted)
    }

    fn write(&self, snapshot: &Snapshot) -> io::Result<DiskStamp> {
        save::write(snapshot)
    }

    fn rescue(&self, root: &Path, text: &Snapshot) {
        files::rescue(self.state.as_deref(), root, text);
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

    fn watch(&self, root: PathBuf, feed: Feed<Watched>) {
        self.watching.watch(root, feed);
    }

    fn serve(&self, root: &Path, language: Language, feed: Feed<ServerSignal>) {
        self.serving.serve(root, language, feed);
    }

    fn note(&self, server: SubId, note: Note) {
        self.serving.note(server, note);
    }

    fn hover(&self, server: SubId, path: &Path, at: (usize, usize), answer: Later<ServerReply>) {
        self.serving.hover(server, path, at, answer);
    }

    fn outline(&self, server: SubId, path: &Path, answer: Later<ServerReply>) {
        self.serving.outline(server, path, answer);
    }

    fn withdraw(&self, server: SubId, request: RequestId) {
        self.serving.withdraw(server, request);
    }

    fn stop(&self, id: SubId) {
        self.watching.stop(id);
        self.serving.stop(id);
    }
}
