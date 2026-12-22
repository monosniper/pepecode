//! Проверка открытых файлов на диске, слежка за изменениями и чтение сменившегося.

use super::msg::{DiskEvent, DiskMsg, DiskState};
use super::{
    CHECK, ConflictCause, Disk, DiskConflict, FolderWatch, LastWrite, OWN_CHANGE_PERIOD, RELOAD,
    SavedContent, same_history,
};
use crate::{
    exec::{
        Cx,
        view::Project,
        work::{Answer, Query, RequestSlot, WorkQueue},
    },
    files::view::ExpandedFolders,
    status::msg::StatusMsg,
    system::{FileChange, FileStamp, System},
    texts::{
        msg::TextsMsg,
        view::{Text, TextView},
    },
};
use pepe_lib::{diag::COPY_PREFIX, files::disk::save::is_temporary, infra::panics::NOTICE};
use pepe_ui::text::Phrase;
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

/// Читает файл и сравнивает с `contents`.
pub(super) fn compare(system: &dyn System, path: &Path, contents: &[SavedContent]) -> DiskState {
    let stamp = match system.stamp(path) {
        Ok(Some(stamp)) => stamp,
        Ok(None) => return DiskState::Gone,
        Err(_) => return DiskState::Unknown,
    };
    let wanted = contents.first().map(|it| it.snapshot.encoding());
    let (buffer, stamp) = match system.read(path, wanted) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return DiskState::Gone,
        Err(error) => {
            let error = Some(error.to_string());

            return DiskState::Unreadable { stamp, error };
        }
    };
    let mut ours = contents.iter();
    match ours.find(|it| buffer.same_as(&it.snapshot)) {
        Some(SavedContent { snapshot, state }) => DiskState::OurContent {
            revision: snapshot.revision(),
            state: *state,
            stamp,
        },
        None => DiskState::ForeignContent { buffer, stamp },
    }
}

impl Disk {
    /// Нынешний текст и последнее записанное файла.
    fn contents(&self, path: &PathBuf, text: &TextView) -> Vec<SavedContent> {
        let now = SavedContent {
            snapshot: text.snapshot.clone(),
            state: text.state,
        };
        let own = self
            .last_writes
            .get(path)
            .and_then(|own| own.content.clone());

        [now]
            .into_iter()
            .chain(own.filter(same_history(text)))
            .collect()
    }

    /// Проверяет открытый файл на диске; пишущийся проверит конец записи. Файл, который с этой
    /// отметкой не прочесть, снова не читается.
    pub(super) fn check(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        if self.pending_writes.get(path).is_some() || self.active_transcripts.contains(path) {
            return;
        }
        let (known, unread) = (text.disk, self.unreadable.get(path).copied());
        let (contents, revision) = (self.contents(path, text), text.revision());
        let (path, file) = (path.clone(), path.clone());
        let slot = RequestSlot::for_file(CHECK, &path);
        let query = Query::new(WorkQueue::Reads, move |system| match system.stamp(&file) {
            Ok(stamp) if stamp == known => DiskState::Same(stamp),
            Ok(Some(stamp)) if Some(stamp) == unread => {
                DiskState::Unreadable { stamp, error: None }
            }
            _ => compare(system, &file, &contents),
        });
        cx.query(query.in_slot(slot), move |answer| DiskMsg::Checked {
            path: path.clone(),
            revision,
            answer,
        });
    }

    /// Пути сменились: об изменённых снаружи - событие; проверка открытых.
    pub(super) fn handle_changes(&mut self, mut changes: Vec<FileChange>, cx: &mut Cx<Self>) {
        let transient = |name: &std::ffi::OsStr| {
            is_temporary(name) || name.as_encoded_bytes().starts_with(COPY_PREFIX.as_bytes())
        };
        changes.retain(|it| !it.path.file_name().is_some_and(transient));
        let now = cx.now;
        let recent = |own: &LastWrite| now - own.at < OWN_CHANGE_PERIOD;
        self.last_writes
            .retain(|_, own| recent(own) || own.content.is_some());
        let foreign = |it: &&FileChange| !self.last_writes.get(&it.path).is_some_and(recent);
        let foreign: Vec<&FileChange> = changes.iter().filter(foreign).collect();
        if !foreign.is_empty() {
            let moved = foreign.iter().filter(|it| it.existence_changed);
            cx.emit(DiskEvent::Changed {
                paths: foreign.iter().map(|it| it.path.clone()).collect(),
                moved: moved.map(|it| it.path.clone()).collect(),
                all: false,
            });
        }
        for change in &changes {
            self.check(&change.path, cx);
        }
    }

    /// Слежка - за каждым каталогом, чьё содержимое показано или открыто. Прежние не
    /// перезапускаются: сказанное ими и ещё не услышанное не теряется.
    pub(super) fn update_watches(&mut self, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&());
        let folders = cx.read::<ExpandedFolders>(&()).into_iter().flatten();
        let parents = cx.ids::<Text>().filter_map(|path| path.parent());
        let dirs = root.into_iter().chain(folders).map(PathBuf::as_path);
        let dirs = dirs
            .chain(parents)
            .filter(|dir| !dir.as_os_str().is_empty());
        let wanted: BTreeSet<&Path> = dirs.collect();
        self.folder_watches.retain(|dir, _| wanted.contains(&**dir));
        for dir in wanted {
            if !self.folder_watches.contains_key(dir) {
                let sub = cx.subscribe(FolderWatch(dir.to_owned()), DiskMsg::WatchEvent);
                self.folder_watches.insert(dir.to_owned(), sub);
            }
        }
    }

    /// Сменилось что угодно: об этом - событие; проверка всех открытых.
    pub(super) fn check_everything(&mut self, cx: &mut Cx<Self>) {
        cx.emit(DiskEvent::Changed {
            paths: Vec::new(),
            moved: Vec::new(),
            all: true,
        });
        self.check_open_files(cx);
    }

    pub(super) fn check_open_files(&mut self, cx: &mut Cx<Self>) {
        for path in cx.ids::<Text>() {
            self.check(path, cx);
        }
    }

    /// Итог проверки - против нынешней отметки текста, а не той, с которой проверяли. Не узнать,
    /// есть ли файл, - всё остаётся как есть.
    pub(super) fn checked(
        &mut self,
        path: PathBuf,
        revision: u64,
        check: DiskState,
        cx: &mut Cx<Self>,
    ) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        if self.pending_writes.get(&path).is_some() {
            return;
        }
        let views = match &check {
            DiskState::Unknown => return,
            DiskState::Same(stamp) => *stamp,
            DiskState::Gone => None,
            DiskState::OurContent { stamp, .. }
            | DiskState::ForeignContent { stamp, .. }
            | DiskState::Unreadable { stamp, .. } => Some(*stamp),
        };
        // Вопрос о файле только для чтения - о том файле, которому отказала запись: сменился
        // файл - вопрос о нём заново.
        let read_only =
            |asked: &DiskConflict| matches!(asked.cause, ConflictCause::ReadOnly { .. });
        if let Some(asked) = self.conflicts.get(&path).filter(|it| read_only(it)) {
            if asked.disk_stamp == views {
                return;
            }
            self.conflicts.remove(&path, cx);
        }
        if views == text.disk {
            self.conflicts.remove(&path, cx);
            return;
        }
        if let Some(asked) = self.conflicts.get_mut(&path, cx) {
            asked.disk_stamp = views;
        }
        match check {
            // Текст с тех пор взял другую отметку.
            DiskState::Same(_) => self.check(&path, cx),
            DiskState::Unknown => {}
            DiskState::Gone => self.open_conflict(path, views, cx),
            DiskState::ForeignContent { .. } if text.dirty => self.open_conflict(path, views, cx),
            DiskState::OurContent { .. } | DiskState::ForeignContent { .. } => {
                self.apply_disk_state(path, revision, check, cx)
            }
            DiskState::Unreadable { stamp, error } => {
                self.unreadable.insert(path.clone(), stamp);
                if text.dirty {
                    return self.open_conflict(path, views, cx);
                }
                self.conflicts.remove(&path, cx);
                if let Some(error) = error {
                    let (path, error) = (&path.display(), &error);
                    cx.send(StatusMsg::Fail(Phrase::NotRead { path, error }.to_string()));
                }
            }
        }
    }

    /// Прочитанное - тексту; о другом тексте - проверка заново, как и о том, чего не прочесть.
    fn apply_disk_state(&mut self, path: PathBuf, asked: u64, check: DiskState, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        match check {
            DiskState::OurContent {
                revision,
                state,
                stamp,
            } if revision >= text.loaded => cx.send(TextsMsg::Saved {
                path,
                revision,
                state,
                stamp: Some(stamp),
            }),
            // Текст остаётся: в файле больше не текст.
            DiskState::ForeignContent { buffer, stamp }
                if text.supported && !buffer.is_supported() =>
            {
                let said = Phrase::NoLongerText(&path.display()).to_string();
                self.unreadable.insert(path, stamp);
                cx.send(StatusMsg::Show(said));
            }
            DiskState::ForeignContent { buffer, stamp } if text.revision() == asked => {
                cx.send(TextsMsg::Reload {
                    path,
                    revision: asked,
                    buffer,
                    stamp: Some(stamp),
                });
            }
            _ => self.check(&path, cx),
        }
    }

    /// Вопрос о файле есть.
    fn open_conflict(&mut self, path: PathBuf, views: Option<FileStamp>, cx: &mut Cx<Self>) {
        if self.conflicts.get(&path).is_none() {
            let question = DiskConflict {
                cause: ConflictCause::ForeignChange,
                disk_stamp: views,
                reload_revision: None,
            };
            self.conflicts.insert(path, question, cx);
        }
    }

    /// Читает файл, чтобы заменить им текст; вопрос о файле остаётся, пока текст не взял
    /// прочитанное, а чтение одно.
    pub(super) fn reload_from_disk(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let (contents, revision) = (self.contents(&path, text), text.revision());
        let Some(asked) = self.conflicts.get_mut(&path, cx) else {
            return;
        };
        if asked.reload_revision.is_some() {
            return;
        }
        asked.reload_revision = Some(revision);
        let file = path.clone();
        let slot = RequestSlot::for_file(RELOAD, &path);
        let query = Query::new(WorkQueue::Reads, move |system| {
            compare(system, &file, &contents)
        });
        cx.query(query.in_slot(slot), move |answer| DiskMsg::Reloaded {
            path: path.clone(),
            revision,
            answer,
        });
    }

    /// Чтение вместо текста кончилось, чем бы ни кончилось.
    pub(super) fn reloaded(
        &mut self,
        path: PathBuf,
        revision: u64,
        answer: Answer<DiskState>,
        cx: &mut Cx<Self>,
    ) {
        let Some(asked) = self.conflicts.get_mut(&path, cx) else {
            return;
        };
        if asked.reload_revision.take() != Some(revision)
            || self.pending_writes.get(&path).is_some()
        {
            return;
        }
        let Answer::Fresh(check) = answer else {
            return cx.send(StatusMsg::Fail(NOTICE.into()));
        };
        if let DiskState::Unreadable {
            error: Some(error), ..
        } = &check
        {
            cx.send(StatusMsg::Fail(format!("{}: {error}", path.display())));
        }
        self.apply_disk_state(path, revision, check, cx);
    }

    /// Прочитанного вместо текста никто не ждёт.
    pub(super) fn forget_reloads(&mut self, cx: &mut Cx<Self>) {
        for path in self.conflicts.ids() {
            if let Some(asked) = self.conflicts.get_mut(&path, cx) {
                asked.reload_revision = None;
            }
        }
    }
}
