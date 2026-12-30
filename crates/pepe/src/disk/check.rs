//! Сверка открытых файлов с диском, слежка за каталогами и чтение изменённых снаружи файлов.

use super::msg::{DiskEvent, DiskMsg, DiskState};
use super::{
    CHECK, ConflictCause, Disk, DiskConflict, FolderWatch, LastWrite, OWN_CHANGE_PERIOD,
    RECENT_WRITE, RELOAD, SavedContent, same_history,
};
use crate::{
    config::view::SettingsFiles,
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
use pepe_core::IndentationLayer;
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

use pepe_lib::{
    diag::COPY_PREFIX,
    files::{disk::save::is_temporary, untitled::is_untitled},
    infra::{failure::Failure, panics::internal_error},
};
use pepe_ui::text::{Phrase, shown};

/// Читает файл и сравнивает его с содержимым, которое писали мы: `contents`.
pub(super) fn compare(system: &dyn System, path: &Path, contents: &[SavedContent]) -> DiskState {
    let stamp = match system.stamp(path) {
        Ok(Some(stamp)) => stamp,
        Ok(None) => return DiskState::Gone,
        Err(_) => return DiskState::Unknown,
    };
    let encoding = contents.first().map(|it| it.snapshot.encoding());
    let (buffer, stamp) = match system.read(path, encoding) {
        Ok(content) => content,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return DiskState::Gone,
        Err(error) => {
            let error = Some(Failure::from(error));

            return DiskState::Unreadable { stamp, error };
        }
    };
    let mut candidates = contents.iter();
    match candidates.find(|it| buffer.same_as(&it.snapshot)) {
        Some(SavedContent { snapshot, state }) => DiskState::OurContent {
            revision: snapshot.revision(),
            state: *state,
            stamp,
        },
        None => DiskState::ForeignContent {
            detected_indentation: IndentationLayer::detect(&buffer.snapshot()),
            buffer,
            stamp,
        },
    }
}

/// Сообщает об изменениях, сделанных снаружи.
fn emit_changed(foreign: &[&FileChange], cx: &mut Cx<Disk>) {
    if foreign.is_empty() {
        return;
    }
    let existence_changed = foreign.iter().filter(|it| it.existence_changed);
    cx.emit(DiskEvent::Changed {
        paths: foreign.iter().map(|it| it.path.clone()).collect(),
        created_or_deleted: existence_changed.map(|it| it.path.clone()).collect(),
        all: false,
    });
}

impl Disk {
    /// Содержимое, которое считается нашим: нынешний текст и последнее, что записали в файл.
    fn contents(&self, path: &PathBuf, text: &TextView) -> Vec<SavedContent> {
        let current = SavedContent {
            snapshot: text.snapshot.clone(),
            state: text.state,
        };
        let last_written = self
            .last_writes
            .get(path)
            .and_then(|last_write| last_write.content.clone());

        [current]
            .into_iter()
            .chain(last_written.filter(same_history(text)))
            .collect()
    }

    /// Сверяет открытый файл с диском. Файл, который сейчас пишется, сверится после записи. Если с
    /// этой отметкой файл уже не удалось прочесть, он не читается снова.
    ///
    /// У безымянного текста файла нет.
    pub(super) fn check(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        if is_untitled(path) {
            return;
        }
        let Some(text) = cx.read::<Text>(path) else {
            return;
        };
        if self.pending_writes.get(path).is_some() {
            return;
        }
        let (known_stamp, unreadable_stamp) = (text.disk, self.unreadable.get(path).copied());
        let (contents, revision) = (self.contents(path, text), text.revision());
        let (path, file) = (path.clone(), path.clone());
        let slot = RequestSlot::for_file(CHECK, &path);
        let query = Query::new(WorkQueue::Reads, move |system| match system.stamp(&file) {
            Ok(stamp) if stamp == known_stamp => DiskState::Same(stamp),
            Ok(Some(stamp)) if Some(stamp) == unreadable_stamp => {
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

    /// Слежка сообщила об изменениях: событие получают только те, что сделаны не нами, а сверяются
    /// все открытые файлы из списка. Чьё изменение у файла, который редактор только что писал,
    /// говорит отметка файла.
    pub(super) fn handle_changes(&mut self, mut changes: Vec<FileChange>, cx: &mut Cx<Self>) {
        let is_transient = |name: &std::ffi::OsStr| {
            is_temporary(name) || name.as_encoded_bytes().starts_with(COPY_PREFIX.as_bytes())
        };
        changes.retain(|it| !it.path.file_name().is_some_and(is_transient));
        let now = cx.now;
        let is_recent = |last_write: &LastWrite| now - last_write.at < OWN_CHANGE_PERIOD;
        self.last_writes
            .retain(|_, last_write| is_recent(last_write) || last_write.content.is_some());
        let is_foreign = |it: &&FileChange| !self.last_writes.get(&it.path).is_some_and(is_recent);
        let (foreign, recent): (Vec<&FileChange>, Vec<_>) = changes.iter().partition(is_foreign);
        emit_changed(&foreign, cx);
        for change in recent {
            let change = change.clone();
            let slot = RequestSlot::for_file(RECENT_WRITE, &change.path);
            let query = Query::new(WorkQueue::Reads, move |system| {
                let stamp = system.stamp(&change.path);

                stamp.ok().map(|stamp| (change, stamp))
            });
            cx.query(query.in_slot(slot), DiskMsg::RecentWriteChecked);
        }
        for change in &changes {
            self.check(&change.path, cx);
        }
    }

    /// Прочитана отметка файла, который редактор недавно писал: если его изменили снаружи, она не
    /// та, что после записи. О файле, который пишется и сейчас, слежка сообщит ещё раз.
    pub(super) fn recent_write_checked(
        &mut self,
        answer: Answer<Option<(FileChange, Option<FileStamp>)>>,
        cx: &mut Cx<Self>,
    ) {
        let (Answer::Fresh(Some((change, stamp))) | Answer::Cached(Some((change, stamp)))) = answer
        else {
            return;
        };
        let last_write = self.last_writes.get(&change.path);
        let is_foreign = last_write.is_none_or(|last_write| last_write.stamp != stamp);
        if is_foreign && self.pending_writes.get(&change.path).is_none() {
            emit_changed(&[&change], cx);
        }
    }

    /// Следит за каждым каталогом, чьё содержимое показано или открыто, и за каталогами файлов
    /// настроек. Слежка, которая ещё нужна,
    /// не перезапускается: иначе потерялись бы её ещё не разобранные события.
    pub(super) fn update_watches(&mut self, cx: &mut Cx<Self>) {
        let root = cx.read::<Project>(&());
        let folders = cx.read::<ExpandedFolders>(&()).into_iter().flatten();
        let files = cx.ids::<Text>().filter(|path| !is_untitled(path));
        let settings_files = cx.read::<SettingsFiles>(&()).into_iter().flatten();
        let parents = (files.chain(settings_files)).filter_map(|path| path.parent());
        let dirs = root.into_iter().chain(folders).map(PathBuf::as_path);
        let dirs = dirs
            .chain(parents)
            .filter(|dir| !dir.as_os_str().is_empty());
        let watched_dirs: BTreeSet<&Path> = dirs.collect();
        self.folder_watches
            .retain(|dir, _| watched_dirs.contains(&**dir));
        for dir in watched_dirs {
            if !self.folder_watches.contains_key(dir) {
                let subscription = cx.subscribe(FolderWatch(dir.to_owned()), DiskMsg::WatchEvent);
                self.folder_watches.insert(dir.to_owned(), subscription);
            }
        }
    }

    /// Могло измениться что угодно: сообщает об этом событием и сверяет все открытые файлы.
    pub(super) fn check_everything(&mut self, cx: &mut Cx<Self>) {
        cx.emit(DiskEvent::Changed {
            paths: Vec::new(),
            created_or_deleted: Vec::new(),
            all: true,
        });
        self.check_open_files(cx);
    }

    pub(super) fn check_open_files(&mut self, cx: &mut Cx<Self>) {
        for path in cx.ids::<Text>() {
            self.check(path, cx);
        }
    }

    /// Сверка кончилась. Её итог сравнивается с нынешней отметкой текста: она могла смениться, пока
    /// шла сверка. Если неизвестно, есть ли файл, ничего не меняется.
    pub(super) fn state_checked(
        &mut self,
        path: PathBuf,
        revision: u64,
        disk_state: DiskState,
        cx: &mut Cx<Self>,
    ) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        if self.pending_writes.get(&path).is_some() {
            return;
        }
        let disk_stamp = match &disk_state {
            DiskState::Unknown => return,
            DiskState::Same(stamp) => *stamp,
            DiskState::Gone => None,
            DiskState::OurContent { stamp, .. }
            | DiskState::ForeignContent { stamp, .. }
            | DiskState::Unreadable { stamp, .. } => Some(*stamp),
        };
        // Вопрос о файле только для чтения относится к тому файлу, который не дал себя записать.
        // Если файл с тех пор сменился, вопрос задаётся заново.
        let is_read_only =
            |conflict: &DiskConflict| matches!(conflict.cause, ConflictCause::ReadOnly { .. });
        if let Some(conflict) = self.conflicts.get(&path).filter(|it| is_read_only(it)) {
            if conflict.disk_stamp == disk_stamp {
                return;
            }
            self.conflicts.remove(&path, cx);
        }
        if disk_stamp == text.disk {
            self.conflicts.remove(&path, cx);
            return;
        }
        if let Some(conflict) = self.conflicts.get_mut(&path, cx) {
            conflict.disk_stamp = disk_stamp;
        }
        match disk_state {
            // Пока шла сверка, текст запомнил другую отметку.
            DiskState::Same(_) => self.check(&path, cx),
            DiskState::Unknown => {}
            DiskState::Gone => self.open_conflict(path, disk_stamp, cx),
            DiskState::ForeignContent { .. } if text.is_dirty => {
                self.open_conflict(path, disk_stamp, cx)
            }
            DiskState::OurContent { .. } | DiskState::ForeignContent { .. } => {
                self.apply_disk_state(path, revision, disk_state, cx)
            }
            DiskState::Unreadable { stamp, error } => {
                self.unreadable.insert(path.clone(), stamp);
                if text.is_dirty {
                    return self.open_conflict(path, disk_stamp, cx);
                }
                self.conflicts.remove(&path, cx);
                if let Some(error) = error {
                    let failure = error.of(Phrase::NotRead(shown(path.display())));
                    cx.send(StatusMsg::Fail(failure.into()));
                }
            }
        }
    }

    /// Передаёт тексту прочитанное с диска. Если сверяли другую ревизию текста или файл не
    /// прочесть, сверяет заново.
    fn apply_disk_state(
        &mut self,
        path: PathBuf,
        checked_revision: u64,
        disk_state: DiskState,
        cx: &mut Cx<Self>,
    ) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        match disk_state {
            DiskState::OurContent {
                revision,
                state,
                stamp,
            } if revision >= text.history_start => cx.send(TextsMsg::Saved {
                path,
                revision,
                state,
                stamp: Some(stamp),
            }),
            // Файл перестал быть текстовым: вкладка остаётся с прежним текстом. Указатель Git LFS
            // его заменяет: содержимое можно скачать.
            DiskState::ForeignContent { buffer, stamp, .. }
                if text.is_supported && !buffer.is_supported() && !buffer.is_pointer() =>
            {
                let message = Phrase::NoLongerText(shown(path.display())).to_string();
                self.unreadable.insert(path, stamp);
                cx.send(StatusMsg::Show(message));
            }
            DiskState::ForeignContent {
                buffer,
                detected_indentation,
                stamp,
            } if text.revision() == checked_revision => {
                cx.send(TextsMsg::Reload {
                    path,
                    revision: checked_revision,
                    buffer,
                    detected_indentation,
                    stamp: Some(stamp),
                });
            }
            _ => self.check(&path, cx),
        }
    }

    /// Задаёт вопрос о файле, если он ещё не задан.
    fn open_conflict(&mut self, path: PathBuf, disk_stamp: Option<FileStamp>, cx: &mut Cx<Self>) {
        if self.conflicts.get(&path).is_none() {
            let conflict = DiskConflict {
                cause: ConflictCause::ForeignChange,
                disk_stamp,
                reload_revision: None,
            };
            self.conflicts.insert(path, conflict, cx);
        }
    }

    /// Читает файл, чтобы заменить им текст. Второе чтение не начинается, пока идёт первое. Вопрос
    /// о файле остаётся, пока текст не возьмёт прочитанное.
    pub(super) fn reload_from_disk(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.read::<Text>(&path) else {
            return;
        };
        let (contents, revision) = (self.contents(&path, text), text.revision());
        let Some(conflict) = self.conflicts.get_mut(&path, cx) else {
            return;
        };
        if conflict.reload_revision.is_some() {
            return;
        }
        conflict.reload_revision = Some(revision);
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

    /// Чтение, начатое в `reload_from_disk`, кончилось.
    pub(super) fn file_reloaded(
        &mut self,
        path: PathBuf,
        revision: u64,
        answer: Answer<DiskState>,
        cx: &mut Cx<Self>,
    ) {
        let Some(conflict) = self.conflicts.get_mut(&path, cx) else {
            return;
        };
        if conflict.reload_revision.take() != Some(revision)
            || self.pending_writes.get(&path).is_some()
        {
            return;
        }
        let Answer::Fresh(disk_state) = answer else {
            return cx.send(StatusMsg::Fail(internal_error().into()));
        };
        if let DiskState::Unreadable {
            error: Some(error), ..
        } = &disk_state
        {
            let failure = error.clone().of(Phrase::OfFile(shown(path.display())));
            cx.send(StatusMsg::Fail(failure.into()));
        }
        self.apply_disk_state(path, revision, disk_state, cx);
    }

    /// Забывает о чтениях, начатых в `reload_from_disk`: их итог уже никто не ждёт.
    pub(super) fn forget_reloads(&mut self, cx: &mut Cx<Self>) {
        for path in self.conflicts.ids() {
            if let Some(conflict) = self.conflicts.get_mut(&path, cx) {
                conflict.reload_revision = None;
            }
        }
    }
}
