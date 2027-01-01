//! Файлы открытых текстов на диске: слежка за изменениями снаружи, запись, вопросы о файле, который
//! разошёлся с текстом.

mod check;
mod encoding;
pub mod msg;
mod save_as;
pub mod view;

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use pepe_core::{Snapshot, visible_path};
use pepe_lib::infra::failure::Failure;
use pepe_ui::{
    draw::parts::Tone,
    text::{Phrase, UiText, shown, t},
};

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, QuestionId,
        RedrawNeed, Responder, Service, TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::Input,
        view::{AreaId, FileQuestion, FileQuestionView, Point, Window, WorkRank},
        views_from_state,
        work::{
            Answer, Query, RequestSlot, Subscription, SubscriptionSender, SubscriptionSource,
            WorkQueue,
        },
    },
    status::view::{StandingNotice, StandingNoticeView, StandingRank},
    system::{FileStamp, Replacement, System, WatchEvent, WriteError},
    texts::{
        msg::TextsMsg,
        view::{Text, TextView},
    },
};
use check::compare;
use msg::{
    AskedFile, ClosedFileWrite, DiskEvent, DiskMsg, DiskReply, DiskRequest, DiskState, Overwrite,
    ReplaceSummary, SaveFailure, WriteResult,
};
use view::{OWN_CHANGE_PERIOD, PendingWrite};

const FULL_CHECK_DEADLINE: &str = "полная сверка";

struct PendingWriteState {
    revision: u64,
}

/// Файлы, чья последняя запись не удалась, и почему. Меняются, когда кончились все записи.
struct FailedWrites {
    first: (PathBuf, SaveFailure),
    count: usize,
}

impl ComputeView<StandingNotice> for FailedWrites {
    fn compute_view(&self, (): &(), _: &mut TrackingReader) -> StandingNoticeView {
        let (path, failure) = &self.first;
        let first = failure.of(path).text;
        let text = match self.count {
            1 => first,
            count => {
                let first = first.into();

                Phrase::NotWrittenFiles { first, count }.into()
            }
        };

        StandingNoticeView {
            rank: StandingRank::BelowNotices,
            tone: Tone::Error,
            text,
        }
    }
}

/// Почему о файле спрашивают.
#[derive(Clone, Copy, PartialEq)]
enum ConflictCause {
    /// Файл изменён или удалён снаружи.
    ForeignChange,
    /// Файл только для чтения, и записать его не удалось; `overwrite` - на что согласились перед
    /// записью.
    ReadOnly { overwrite: Overwrite },
}

/// Вопрос о файле, который разошёлся с текстом.
struct DiskConflict {
    cause: ConflictCause,
    /// Отметка файла при последней сверке; `None` - файла нет.
    disk_stamp: Option<FileStamp>,
    /// Идёт чтение файла взамен текста этой ревизии.
    reload_revision: Option<u64>,
}

/// Содержимое текста: снимок и номер состояния в истории правок.
#[derive(Clone)]
struct SavedContent {
    snapshot: Snapshot,
    state: u64,
}

/// Последняя запись файла редактором.
struct LastWrite {
    at: Instant,
    /// Что записано; забывается, когда текст закрывают.
    content: Option<SavedContent>,
    /// Отметка файла после последней удачной записи.
    stamp: Option<FileStamp>,
}

#[derive(Default)]
pub struct Disk {
    /// Слежка по каталогам: корень проекта, раскрытые в дереве и каталоги открытых текстов.
    folder_watches: BTreeMap<PathBuf, Subscription>,
    /// Вопросы о файлах, по одному на путь.
    conflicts: TrackedMap<DiskConflict>,
    pending_writes: TrackedMap<PendingWriteState>,
    failed_writes: TrackedMap<FailedWrites>,
    /// Неудачи записей, пока идут другие.
    write_failures: Vec<(PathBuf, SaveFailure)>,
    last_writes: HashMap<PathBuf, LastWrite>,
    unreadable: HashMap<PathBuf, FileStamp>,
    /// Идущая замена по проекту: сколько файлов ещё пишется и что уже сделано.
    project_replace: Option<(usize, ReplaceSummary)>,
    /// Когда сверить с диском всё сразу.
    full_check_at: Option<Instant>,
    /// Было ли окно в фокусе.
    focused: bool,
    /// Точка, у которой открывается меню кодировки: над кодировкой в строке статуса.
    anchor: Option<Point>,
    /// Номера открытия текстов, которые ждут файла от окна системы; о первом оно спрашивает сейчас
    /// или он уже пишется.
    texts_to_place: VecDeque<u64>,
}

views_from_state! { Disk {
    pending_writes: PendingWriteState[path: PathBuf] => { PendingWrite(path) }
    failed_writes: FailedWrites[id: ()] => { StandingNotice(ComponentId::Disk) }
    conflicts: DiskConflict[path: PathBuf] => { FileQuestion((ComponentId::Disk, path)) }
} }

impl ComputeView<PendingWrite> for PendingWriteState {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> u64 {
        self.revision
    }
}

#[derive(Clone, Copy)]
enum ConflictChoice {
    /// Записать текст вкладки поверх файла.
    KeepMine,
    TakeFromDisk,
    Close,
    /// Записать поверх файла только для чтения.
    WriteReadOnly,
    /// Ничего не решать; правки остаются во вкладке, а о чужой перемене запись спросит снова.
    Cancel,
}

/// Варианты ответа на вопрос; при открытии выбран последний. `is_deleted` - файла больше нет,
/// `is_dirty` - в тексте есть правки. Вопрос появляется сам, посреди набора, поэтому с правками
/// выбран тот, от которого ничего не теряется.
fn choices(
    cause: ConflictCause,
    is_deleted: bool,
    is_dirty: bool,
) -> &'static [(ConflictChoice, UiText)] {
    if let ConflictCause::ReadOnly { .. } = cause {
        return &[
            (ConflictChoice::WriteReadOnly, UiText::WriteReadOnly),
            (ConflictChoice::Cancel, UiText::Cancel),
        ];
    }
    match (is_deleted, is_dirty) {
        (false, false) => &[
            (ConflictChoice::KeepMine, UiText::WriteOwn),
            (ConflictChoice::TakeFromDisk, UiText::TakeFromDisk),
        ],
        (false, true) => &[
            (ConflictChoice::KeepMine, UiText::WriteOwn),
            (ConflictChoice::TakeFromDisk, UiText::TakeFromDisk),
            (ConflictChoice::Cancel, UiText::Later),
        ],
        (true, true) => &[
            (ConflictChoice::KeepMine, UiText::SaveAgain),
            (ConflictChoice::Close, UiText::CloseTab),
            (ConflictChoice::Cancel, UiText::Later),
        ],
        (true, false) => &[(ConflictChoice::Close, UiText::CloseTab)],
    }
}

impl ComputeView<FileQuestion> for DiskConflict {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> FileQuestionView {
        let name = visible_path(path.file_name().unwrap_or_default());
        let is_deleted = self.disk_stamp.is_none();
        let is_read_only = matches!(self.cause, ConflictCause::ReadOnly { .. });
        let title = match is_deleted {
            _ if is_read_only => UiText::FileIsReadOnly,
            true => UiText::FileDeletedFromDisk,
            false => UiText::FileChangedOnDisk,
        };
        let is_dirty = views.read::<Text>(path).is_some_and(|text| text.is_dirty);
        let choices = choices(self.cause, is_deleted, is_dirty);
        let text = match (is_deleted, is_dirty) {
            _ if is_read_only => UiText::ReadOnlyWithEdits,
            (false, true) => UiText::ChangedWithEdits,
            (false, false) => UiText::ChangedNoEdits,
            (true, true) => UiText::DeletedWithEdits,
            (true, false) => UiText::DeletedTabCloses,
        };

        FileQuestionView {
            title: t(title).into(),
            name: name.into_text(),
            text: t(text).into(),
            options: choices.iter().map(|(_, label)| t(*label).into()).collect(),
            primary: choices.len() - 1,
            cancel: (choices.iter()).position(|(it, _)| matches!(it, ConflictChoice::Cancel)),
            shown: path.clone(),
        }
    }
}

struct FolderWatch(PathBuf);

impl SubscriptionSource for FolderWatch {
    type Item = WatchEvent;

    fn open(self, system: &dyn System, sender: SubscriptionSender<WatchEvent>) {
        system.watch(self.0, sender);
    }
}

/// Записано ли содержимое после того, как текст последний раз загрузили с диска: ревизии прежней
/// загрузки с нынешними не сравнить.
fn same_history(text: &TextView) -> impl Fn(&SavedContent) -> bool {
    let loaded_revision = text.history_start;

    move |content| content.snapshot.revision() >= loaded_revision
}

/// Пишет снимок в его файл. Если к самой записи файл уже не `expected`, запись отказывает; без
/// `expected` он не сверяется.
fn write_snapshot(
    system: &dyn System,
    snapshot: &Snapshot,
    overwrite: Overwrite,
    expected: Option<AskedFile>,
) -> WriteResult {
    if let Some(character) = snapshot.unencodable() {
        return WriteResult::Unencodable(character);
    }
    let expected = expected.map(|AskedFile(stamp)| stamp);
    let current_stamp = || system.stamp(snapshot.path()).ok().flatten();
    match system.write(snapshot, overwrite.read_only, expected) {
        Ok(stamp) => WriteResult::Done(stamp),
        Err(WriteError::ReadOnly) => WriteResult::ReadOnly {
            stamp: current_stamp(),
            overwrite,
        },
        Err(WriteError::Changed) => WriteResult::Refused(current_stamp()),
        Err(WriteError::Io(error)) => WriteResult::Failed(error.into()),
    }
}

/// Пишет файл, который не открыт, если с чтения он на диске не изменился.
fn write_closed(system: &dyn System, write: &ClosedFileWrite) -> WriteResult {
    match system.stamp(write.snapshot.path()) {
        Err(error) => WriteResult::Failed(error.into()),
        Ok(stamp) if AskedFile(stamp) != write.read_file => WriteResult::Refused(stamp),
        Ok(_) => write_snapshot(
            system,
            &write.snapshot,
            Overwrite::default(),
            Some(write.read_file),
        ),
    }
}

const CHECK: &str = "check";
const RELOAD: &str = "take";
const RECENT_WRITE: &str = "recent write";

impl Disk {
    /// Записывает снимок; если файла нет, создаёт его. Если отметка файла не та, что знает текст или
    /// видел пользователь, соглашаясь писать поверх, файл изменён снаружи, и запись отказывает -
    /// кроме случая, когда в нём лежит то, что мы записали сами.
    fn write(&mut self, snapshot: Snapshot, state: u64, overwrite: Overwrite, cx: &mut Cx<Self>) {
        let (path, revision) = (snapshot.path().to_owned(), snapshot.revision());
        let content = Some(SavedContent {
            snapshot: snapshot.clone(),
            state,
        });
        let previous_write = self.last_writes.remove(&path);
        let last_write = LastWrite {
            at: cx.now,
            content,
            stamp: previous_write.as_ref().and_then(|it| it.stamp),
        };
        self.last_writes.insert(path.clone(), last_write);
        let previous_content = previous_write.and_then(|it| it.content);
        self.write_started(path.clone(), revision, cx);
        let text = cx.read::<Text>(&path);
        let previous_content =
            previous_content.filter(|it| text.is_some_and(|text| same_history(text)(it)));
        let known_stamp = text.and_then(|text| text.disk);
        let asked_file = overwrite.foreign_change;
        let file = path.clone();
        let query = Query::new(WorkQueue::Writes, move |system| {
            let is_known = |stamp: FileStamp| {
                known_stamp == Some(stamp) || asked_file == Some(AskedFile(Some(stamp)))
            };
            let is_checked = known_stamp.is_some() || asked_file.is_some();
            let checked_file = match is_checked.then(|| system.stamp(&file)) {
                Some(Err(error)) => return WriteResult::Failed(error.into()),
                Some(Ok(Some(stamp))) if !is_known(stamp) => {
                    match compare(system, &file, previous_content.as_slice()) {
                        DiskState::OurContent { .. } => Some(AskedFile(Some(stamp))),
                        DiskState::Gone => Some(AskedFile(None)),
                        _ => return WriteResult::Refused(Some(stamp)),
                    }
                }
                Some(Ok(stamp)) => Some(AskedFile(stamp)),
                None => None,
            };
            write_snapshot(system, &snapshot, overwrite, checked_file)
        });
        cx.query(
            query.shown(UiText::WorkSaving, WorkRank::Requested),
            move |answer| DiskMsg::Written {
                path: path.clone(),
                revision,
                state,
                answer,
            },
        );
    }

    /// Запись кончилась: тексту достаётся новая отметка файла, остальным - событие. Файл считается
    /// пишущимся, пока они всё это не получат.
    fn write_finished(
        &mut self,
        path: PathBuf,
        revision: u64,
        state: u64,
        answer: Answer<WriteResult>,
        cx: &mut Cx<Self>,
    ) {
        if let Some(last_write) = self.last_writes.get_mut(&path) {
            last_write.at = cx.now;
            if let Answer::Fresh(WriteResult::Done(stamp)) = &answer {
                last_write.stamp = Some(*stamp);
            }
        }
        let failure = match answer {
            Answer::Fresh(WriteResult::Done(stamp)) => {
                let path = path.clone();
                cx.send(TextsMsg::Saved {
                    path,
                    revision,
                    state,
                    stamp: Some(stamp),
                });

                None
            }
            Answer::Fresh(WriteResult::Refused(_)) => Some(SaveFailure::ChangedOutside),
            Answer::Fresh(WriteResult::ReadOnly { stamp, overwrite }) => {
                self.ask_write_read_only(path.clone(), stamp, overwrite, cx);

                Some(SaveFailure::ReadOnly)
            }
            Answer::Fresh(WriteResult::Unencodable(character)) => {
                self.ask_save_utf8(path.clone(), character, cx);

                Some(SaveFailure::Unencodable(character))
            }
            Answer::Fresh(WriteResult::Failed(error)) => Some(SaveFailure::Io(error)),
            Answer::Cached(_) | Answer::Failed => Some(SaveFailure::Panicked),
        };
        let write_ended = DiskMsg::WriteEnded {
            path: path.clone(),
            revision,
        };
        if let Some(failure) = &failure {
            self.write_failed(&path, failure);
        }
        if failure.is_some() {
            cx.emit(DiskEvent::Written { path, failure });
            cx.send(write_ended);
        } else {
            cx.send(write_ended);
            cx.emit(DiskEvent::Written { path, failure });
        }
    }

    /// Файл `path` оказался только для чтения: спрашивает, писать ли поверх.
    fn ask_write_read_only(
        &mut self,
        path: PathBuf,
        disk_stamp: Option<FileStamp>,
        overwrite: Overwrite,
        cx: &mut Cx<Self>,
    ) {
        if cx.read::<Text>(&path).is_some() {
            let conflict = DiskConflict {
                cause: ConflictCause::ReadOnly { overwrite },
                disk_stamp,
                reload_revision: None,
            };
            self.conflicts.insert(path, conflict, cx);
        }
    }

    /// Заменяет в файлах `files`: каждый пишет отдельная работа. Файл не трогается, если он
    /// изменился с тех пор, как его прочли для замены, или открыт с правками.
    fn replace_in_files(
        &mut self,
        files: Vec<PathBuf>,
        replacement: &Arc<Replacement>,
        text_summary: ReplaceSummary,
        cx: &mut Cx<Self>,
    ) {
        let (files_left, summary) = self.project_replace.get_or_insert_default();
        summary.count += text_summary.count;
        summary.files += text_summary.files;
        summary.errors.extend(text_summary.errors);
        summary.is_truncated |= text_summary.is_truncated;
        for path in files {
            if cx.read::<Text>(&path).is_some_and(|text| text.is_dirty) {
                let reason = UiText::ChangedMeanwhile;
                summary
                    .errors
                    .push(replacement.failure(&path, reason.into()));
                continue;
            }
            *files_left += 1;
            let (file, replacement) = (path.clone(), replacement.clone());
            let query = Query::new(WorkQueue::Writes, move |system| {
                system.replace_in_file(&file, &replacement)
            });
            cx.query(
                query.shown(UiText::WorkReplacing, WorkRank::Requested),
                move |answer| DiskMsg::FileReplaced {
                    path: path.clone(),
                    answer,
                },
            );
        }
        self.finish_replace(cx);
    }

    /// Файл `path` заменён или не удалось: прибавляет итог к общему и сверяет открытый файл с
    /// диском.
    fn file_replaced(
        &mut self,
        path: &PathBuf,
        answer: Answer<Result<usize, Failure>>,
        cx: &mut Cx<Self>,
    ) {
        if let Some((files_left, summary)) = &mut self.project_replace {
            *files_left = files_left.saturating_sub(1);
            match answer {
                Answer::Fresh(Ok(0)) => {}
                Answer::Fresh(Ok(count)) => {
                    summary.count += count;
                    summary.files += 1;
                }
                Answer::Fresh(Err(error)) => summary.errors.push(error),
                Answer::Cached(_) | Answer::Failed => {
                    let file = Phrase::OfFile(shown(visible_path(path)));
                    let failure = Failure::from(UiText::InternalError).of(file);
                    summary.errors.push(failure);
                }
            }
        }
        self.check(path, cx);
        self.finish_replace(cx);
    }

    /// Если не осталось файлов, которые ещё пишутся, сообщает общий итог замены.
    fn finish_replace(&mut self, cx: &mut Cx<Self>) {
        if let Some((_, summary)) = self
            .project_replace
            .take_if(|(files_left, _)| *files_left == 0)
        {
            cx.emit(DiskEvent::ReplaceFinished);
            cx.tell_notice(summary.notice(ComponentId::Disk));
        }
    }

    /// Итог записи всеми получен: файл больше не пишется, если за это время не начали новую запись.
    /// Изменения, случившиеся во время записи, находит сверка.
    fn write_ended(&mut self, path: PathBuf, revision: u64, cx: &mut Cx<Self>) {
        let is_same_write = |pending_write: &PendingWriteState| pending_write.revision == revision;
        if self.pending_writes.get(&path).is_some_and(is_same_write) {
            self.pending_writes.remove(&path, cx);
        }
        if self.pending_writes.ids().is_empty() {
            self.writes_finished(cx);
        }
        self.check(&path, cx);
    }

    /// Файл `path` пишется снова: чем кончится эта запись, важнее прежней ошибки.
    fn write_started(&mut self, path: PathBuf, revision: u64, cx: &mut Cx<Self>) {
        (self.write_failures).retain(|(failed_path, _)| *failed_path != path);
        self.pending_writes
            .insert(path, PendingWriteState { revision }, cx);
    }

    fn write_failed(&mut self, path: &Path, failure: &SaveFailure) {
        failure.of(path).log_detail();
        self.write_failures.push((path.to_owned(), failure.clone()));
    }

    /// Все записи кончились: их ошибки сменяют прежние.
    fn writes_finished(&mut self, cx: &mut Cx<Self>) {
        let mut write_failures = std::mem::take(&mut self.write_failures).into_iter();
        let count = write_failures.len();
        self.failed_writes.remove(&(), cx);
        if let Some(first) = write_failures.next() {
            let failed_writes = FailedWrites { first, count };
            self.failed_writes.insert((), failed_writes, cx);
        }
    }
}

impl Component for Disk {
    const ID: ComponentId = ComponentId::Disk;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Window,
        ViewTypeId::Project,
        ViewTypeId::ExpandedFolders,
        ViewTypeId::Text,
        ViewTypeId::SettingsFiles,
    ];
    type Msg = DiskMsg;
    type Event = DiskEvent;

    fn handle(&mut self, msg: DiskMsg, cx: &mut Cx<Self>) {
        match msg {
            DiskMsg::WatchEvent(WatchEvent::Paths(paths)) | DiskMsg::GitChanged(paths) => {
                self.handle_changes(paths, cx)
            }
            DiskMsg::WatchEvent(WatchEvent::EventsLost) => {
                cx.emit(DiskEvent::EventsLost);
                self.check_everything(cx);
            }
            DiskMsg::CheckEverything => self.check_everything(cx),
            DiskMsg::WatchEvent(WatchEvent::Refused(error)) => {
                cx.tell_failure(UiText::WorkSaving, error);
            }
            DiskMsg::RecentWriteChecked(answer) => self.recent_write_checked(answer, cx),
            DiskMsg::Checked {
                path,
                revision,
                answer,
            } => {
                if let Answer::Fresh(disk_state) = answer {
                    self.state_checked(path, revision, disk_state, cx);
                }
            }
            DiskMsg::Write {
                snapshot,
                state,
                overwrite,
            } => self.write(snapshot, state, overwrite, cx),
            DiskMsg::Written {
                path,
                revision,
                state,
                answer,
            } => self.write_finished(path, revision, state, answer, cx),
            DiskMsg::SaveAs(path) => self.save_as(&path, cx),
            DiskMsg::PlaceChosen(answer) => self.place_chosen(answer, cx),
            DiskMsg::WriteAs {
                source,
                snapshot,
                state,
            } => self.write_as(source, snapshot, state, cx),
            DiskMsg::WrittenAs {
                source,
                target,
                revision,
                state,
                answer,
            } => self.written_as((source, target), (revision, state), answer, cx),
            DiskMsg::ReplaceInFiles {
                files,
                swap: replacement,
                done: text_summary,
            } => self.replace_in_files(files, &replacement, text_summary, cx),
            DiskMsg::FileReplaced { path, answer } => self.file_replaced(&path, answer, cx),
            DiskMsg::WriteEnded { path, revision } => self.write_ended(path, revision, cx),
            DiskMsg::Reloaded {
                path,
                revision,
                answer,
            } => self.file_reloaded(path, revision, answer, cx),
            DiskMsg::Encoding { at } => self.encoding_menu(at, cx),
            DiskMsg::EncodingAnswered {
                path,
                question: encoding_question,
                answer,
            } => self.encoding_answered(path, encoding_question, answer, cx),
            DiskMsg::Reread {
                path,
                revision,
                answer,
            } => self.reread_finished(path, revision, answer, cx),
            DiskMsg::Recheck(path) => self.check(&path, cx),
            DiskMsg::Ask(DiskRequest::Settings(settings_write), responder) => {
                let write = move |system: &dyn System| system.write_settings(&settings_write);
                let query = Query::new(WorkQueue::Writes, write)
                    .shown(UiText::WorkSavingSettings, WorkRank::Requested);
                cx.answer_with_query(responder, query, |answer| {
                    DiskReply::Settings(match answer {
                        Answer::Fresh(write_result) => write_result,
                        Answer::Cached(_) | Answer::Failed => Err(UiText::InternalError.into()),
                    })
                });
            }
            DiskMsg::Ask(DiskRequest::ClosedFile(write), responder) => {
                let query = Query::new(WorkQueue::Writes, move |system| {
                    write_closed(system, &write)
                });
                let query = query.shown(UiText::WorkReplacing, WorkRank::Requested);
                cx.answer_with_query(responder, query, |answer| {
                    DiskReply::ClosedFile(match answer {
                        Answer::Fresh(result) => result,
                        Answer::Cached(_) | Answer::Failed => {
                            WriteResult::Failed(UiText::InternalError.into())
                        }
                    })
                });
            }
            DiskMsg::Withdrawn(_) => {}
        }
    }

    /// Запаниковавший `Texts` мог не получить итог записи или чтения: сверяется всё.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        if let Event::Exec(ExecEvent::ComponentPanicked(ComponentId::Texts)) = event {
            self.full_check_at = Some(cx.now);
            self.forget_reloads(cx);
            self.texts_to_place.clear();
        }
    }

    fn changed(&mut self, view_id: &ViewId, cx: &mut Cx<Self>) {
        match view_id {
            ViewId::Window(()) => {
                let focused = cx.read::<Window>(&()).is_some_and(|window| window.focused);
                let was_focused = std::mem::replace(&mut self.focused, focused);
                if focused && !was_focused {
                    self.check_open_files(cx);
                }
            }
            ViewId::Project(()) | ViewId::ExpandedFolders(()) | ViewId::SettingsFiles(()) => {
                self.update_watches(cx);
            }
            ViewId::Text(path) => {
                let text = cx.read::<Text>(path);
                let is_watched = path
                    .parent()
                    .is_some_and(|dir| self.folder_watches.contains_key(dir));
                if text.is_none() || !is_watched {
                    self.update_watches(cx);
                }
                let is_resolved = |conflict: &DiskConflict| {
                    text.is_none_or(|text| match conflict.cause {
                        ConflictCause::ForeignChange => text.disk == conflict.disk_stamp,
                        ConflictCause::ReadOnly { .. } => !text.is_dirty,
                    })
                };
                // Текст взял не то, что видела сверка: файл сменился, пока его читали.
                let is_outdated = |conflict: &DiskConflict| {
                    conflict.disk_stamp.is_some() && text.is_some_and(|text| !text.is_dirty)
                };
                if self.conflicts.get(path).is_some_and(is_resolved) {
                    self.conflicts.remove(path, cx);
                } else if self.conflicts.get(path).is_some_and(is_outdated) {
                    self.check(path, cx);
                }
                if text.is_none() {
                    self.unreadable.remove(path);
                    if let Some(last_write) = self.last_writes.get_mut(path) {
                        last_write.content = None;
                    }
                }
            }
            _ => {}
        }
    }

    fn input(&mut self, _: &AreaId, input: Input, cx: &mut Cx<Self>) {
        let Input::FileQuestionAnswered {
            key: (_, path),
            choice,
        } = input
        else {
            return;
        };
        let (Some(conflict), Some(text)) = (self.conflicts.get(&path), cx.read::<Text>(&path))
        else {
            return;
        };
        let (cause, disk_stamp) = (conflict.cause, conflict.disk_stamp);
        let choices = choices(cause, disk_stamp.is_none(), text.is_dirty);
        match choices.get(choice) {
            Some((ConflictChoice::KeepMine, _)) => {
                cx.cancel(RequestSlot::for_file(RELOAD, &path));
                self.conflicts.remove(&path, cx);
                cx.send(TextsMsg::Save {
                    paths: vec![path],
                    overwrite: Overwrite {
                        foreign_change: Some(AskedFile(disk_stamp)),
                        read_only: false,
                    },
                });
            }
            Some((ConflictChoice::WriteReadOnly, _)) => {
                self.conflicts.remove(&path, cx);
                if let ConflictCause::ReadOnly { overwrite } = cause {
                    cx.send(TextsMsg::Save {
                        paths: vec![path],
                        overwrite: Overwrite {
                            read_only: true,
                            ..overwrite
                        },
                    });
                }
            }
            Some((ConflictChoice::Cancel, _)) => _ = self.conflicts.remove(&path, cx),
            Some((ConflictChoice::TakeFromDisk, _)) => self.reload_from_disk(path, cx),
            Some((ConflictChoice::Close, _)) => {
                cx.send(TextsMsg::CloseDiscarding { paths: vec![path] })
            }
            None => {}
        }
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        self.full_check_at.map(|at| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name: FULL_CHECK_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.full_check_at.take().is_some() {
            self.check_everything(cx);
        }
    }

    /// Слежка, вопросы о файлах, последние записи, счёт идущей замены и фокус окна остаются. Идущие
    /// записи дойдут до конца, но пишущимся не считается ни один файл.
    /// Изменения, которые разбирались во время паники, потеряны, поэтому сверяется всё.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Disk {
            folder_watches: std::mem::take(&mut self.folder_watches),
            conflicts: std::mem::take(&mut self.conflicts),
            failed_writes: std::mem::take(&mut self.failed_writes),
            write_failures: std::mem::take(&mut self.write_failures),
            last_writes: std::mem::take(&mut self.last_writes),
            project_replace: self.project_replace.take(),
            full_check_at: Some(cx.now),
            focused: self.focused,
            ..Disk::default()
        };
        self.writes_finished(cx);
        self.forget_reloads(cx);
    }
}

/// Файл настроек и закрытые файлы пишутся той же очередью работ, что и тексты: их запись и запись
/// вкладки с тем же файлом не затирают друг друга.
impl Service for Disk {
    type Question = DiskRequest;
    type Reply = DiskReply;

    fn question_msg(request: DiskRequest, responder: Responder<Disk>) -> DiskMsg {
        DiskMsg::Ask(request, responder)
    }

    fn withdrawn_msg(id: QuestionId) -> DiskMsg {
        DiskMsg::Withdrawn(id)
    }
}

/// Вопросы о кодировке для сценариев: вид окошек сверяется с настоящими.
#[cfg(test)]
pub(crate) mod questions {
    use std::path::Path;

    use pepe_core::FileEncoding;

    use super::encoding;
    use crate::popup::msg::PopupRequest;

    pub(crate) fn reread(path: &Path, encoding: FileEncoding) -> PopupRequest {
        encoding::reread_request(path, encoding)
    }

    pub(crate) fn unencodable(path: &Path, sign: char, encoding: FileEncoding) -> PopupRequest {
        encoding::unencodable_request(path, sign, encoding)
    }
}
