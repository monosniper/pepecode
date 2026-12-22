//! Файлы открытых текстов на диске: изменения снаружи, запись, вопросы о файле.

mod check;
mod encoding;
pub mod msg;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::Snapshot;
use pepe_lib::infra::panics::NOTICE;
use pepe_ui::text::{Phrase, UiText, t};

use crate::{
    exec::{
        Component, ComponentId, ComputeView, Cx, Deadline, Event, ExecEvent, QuestionId,
        RedrawNeed, Responder, Service, TrackedMap, TrackingReader, ViewId, ViewReader, ViewTypeId,
        input::Input,
        view::{AreaId, FileQuestion, FileQuestionView, Point, Window, WorkIndicator},
        views_from_state,
        work::{
            Answer, Query, RequestSlot, Subscription, SubscriptionSender, SubscriptionSource,
            WorkQueue,
        },
    },
    system::{FileStamp, Replacement, System, WatchEvent, WriteError},
    texts::{
        msg::TextsMsg,
        view::{Text, TextView},
    },
};
use check::compare;
use msg::{DiskEvent, DiskMsg, DiskState, Overwrite, ReplaceSummary, SettingsWrite, WriteResult};
use view::PendingWrite;

/// Сколько после записи файла его изменения считаются своими.
const OWN_CHANGE_PERIOD: Duration = Duration::from_secs(2);

const FULL_CHECK_DEADLINE: &str = "полная сверка";

/// Запись файла.
struct PendingWriteState {
    revision: u64,
}

/// О чём вопрос.
#[derive(Clone, Copy, PartialEq)]
enum ConflictCause {
    /// Файл изменён или удалён снаружи.
    ForeignChange,
    /// Файл только для чтения: запись с согласием `overwrite` ему отказала.
    ReadOnly { overwrite: Overwrite },
}

/// Вопрос о файле.
struct DiskConflict {
    cause: ConflictCause,
    /// Отметка, которую увидела последняя проверка; `None` - файла нет.
    disk_stamp: Option<FileStamp>,
    /// Ревизия текста, вместо которого читается файл с диска.
    reload_revision: Option<u64>,
}

/// Содержимое текста: снимок и номер состояния в истории правок.
#[derive(Clone)]
struct SavedContent {
    snapshot: Snapshot,
    state: u64,
}

/// Последнее своё изменение файла.
struct LastWrite {
    at: Instant,
    /// Последнее записанное; с текстом забыто.
    content: Option<SavedContent>,
}

#[derive(Default)]
pub struct Disk {
    /// Слежки по каталогам: корень проекта, раскрытые в дереве и каталоги открытых текстов.
    folder_watches: BTreeMap<PathBuf, Subscription>,
    /// Вопросы о файлах, по одному на путь.
    conflicts: TrackedMap<DiskConflict>,
    pending_writes: TrackedMap<PendingWriteState>,
    last_writes: HashMap<PathBuf, LastWrite>,
    /// Отметки, с которыми файл прочесть не удалось.
    unreadable: HashMap<PathBuf, FileStamp>,
    /// Замена по проекту: сколько файлов впереди и что сделано.
    project_replace: Option<(usize, ReplaceSummary)>,
    /// Срок полной проверки файлов на диске.
    full_check_at: Option<Instant>,
    /// Фокус был у окна.
    focused: bool,
    /// Где встаёт меню кодировки: у неё в строке статуса.
    anchor: Option<Point>,
    /// Стенограммы идущих чатов.
    active_transcripts: BTreeSet<PathBuf>,
}

views_from_state! { Disk {
    pending_writes: PendingWriteState[path: PathBuf] => { PendingWrite(path) }
    conflicts: DiskConflict[path: PathBuf] => { FileQuestion((ComponentId::Disk, path)) }
} }

impl ComputeView<PendingWrite> for PendingWriteState {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> u64 {
        self.revision
    }
}

#[derive(Clone, Copy)]
enum ConflictChoice {
    /// Записать свой текст поверх.
    KeepMine,
    TakeFromDisk,
    Close,
    /// Записать поверх файла только для чтения.
    WriteReadOnly,
    /// Не писать, правки остаются.
    Cancel,
}

/// Варианты вопроса: файла нет (`gone`), в тексте правки (`dirty`).
fn choices(cause: ConflictCause, gone: bool, dirty: bool) -> &'static [(ConflictChoice, UiText)] {
    if let ConflictCause::ReadOnly { .. } = cause {
        return &[
            (ConflictChoice::WriteReadOnly, UiText::WriteReadOnly),
            (ConflictChoice::Cancel, UiText::Cancel),
        ];
    }
    match (gone, dirty) {
        (false, _) => &[
            (ConflictChoice::KeepMine, UiText::WriteOwn),
            (ConflictChoice::TakeFromDisk, UiText::TakeFromDisk),
        ],
        (true, true) => &[
            (ConflictChoice::KeepMine, UiText::SaveAgain),
            (ConflictChoice::Close, UiText::CloseTab),
        ],
        (true, false) => &[(ConflictChoice::Close, UiText::CloseTab)],
    }
}

impl ComputeView<FileQuestion> for DiskConflict {
    fn compute_view(&self, path: &PathBuf, views: &mut TrackingReader) -> FileQuestionView {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let gone = self.disk_stamp.is_none();
        let read_only = matches!(self.cause, ConflictCause::ReadOnly { .. });
        let title = match gone {
            _ if read_only => UiText::FileIsReadOnly,
            true => UiText::FileDeletedFromDisk,
            false => UiText::FileChangedOnDisk,
        };
        let dirty = views.read::<Text>(path).is_some_and(|text| text.dirty);
        let choices = choices(self.cause, gone, dirty);
        let text = match (gone, dirty) {
            _ if read_only => UiText::ReadOnlyWithEdits,
            (false, true) => UiText::ChangedWithEdits,
            (false, false) => UiText::ChangedNoEdits,
            (true, true) => UiText::DeletedWithEdits,
            (true, false) => UiText::DeletedTabCloses,
        };

        FileQuestionView {
            title: t(title).into(),
            name: name.into_owned(),
            text: t(text).into(),
            options: choices.iter().map(|(_, label)| t(*label).into()).collect(),
            primary: choices.len() - 1,
            cancel: (choices.iter()).position(|(it, _)| matches!(it, ConflictChoice::Cancel)),
            shown: path.clone(),
        }
    }
}

/// Слежка за каталогом.
struct FolderWatch(PathBuf);

impl SubscriptionSource for FolderWatch {
    type Item = WatchEvent;

    fn open(self, system: &dyn System, feed: SubscriptionSender<WatchEvent>) {
        system.watch(self.0, feed);
    }
}

/// Записанное - той же истории правок, что у текста: он с тех пор не перечитан.
fn same_history(text: &TextView) -> impl Fn(&SavedContent) -> bool {
    let loaded = text.loaded;

    move |it| it.snapshot.revision() >= loaded
}

/// Места работ о файле.
const CHECK: &str = "check";
const RELOAD: &str = "take";

impl Disk {
    /// Запись снимка. Файла нет - он создаётся. Отметка на диске не та, что знает текст, -
    /// изменение снаружи не затирается, если там не прежнее своё изменение; не узнать, что там, -
    /// отказ.
    fn write(&mut self, snapshot: Snapshot, state: u64, overwrite: Overwrite, cx: &mut Cx<Self>) {
        let (path, revision) = (snapshot.path().to_owned(), snapshot.revision());
        let last = Some(SavedContent {
            snapshot: snapshot.clone(),
            state,
        });
        let own = LastWrite {
            at: cx.now,
            content: last,
        };
        let before = self
            .last_writes
            .insert(path.clone(), own)
            .and_then(|it| it.content);
        self.pending_writes
            .insert(path.clone(), PendingWriteState { revision }, cx);
        let text = cx.read::<Text>(&path);
        let before = before.filter(|it| text.is_some_and(|text| same_history(text)(it)));
        let known = text.and_then(|text| text.disk);
        let known = known.filter(|_| !overwrite.foreign_change);
        let file = path.clone();
        let query = Query::new(WorkQueue::Writes, move |system| {
            let ours = || {
                let check = compare(system, &file, before.as_slice());

                matches!(check, DiskState::OurContent { .. } | DiskState::Gone)
            };
            match known.map(|known| (known, system.stamp(&file))) {
                Some((_, Err(error))) => return WriteResult::Failed(error.to_string()),
                Some((known, Ok(Some(now)))) if now != known && !ours() => {
                    return WriteResult::Refused;
                }
                _ => {}
            }
            if let Some(sign) = snapshot.unencodable() {
                return WriteResult::Unencodable(sign);
            }
            match system.write(&snapshot, overwrite.read_only) {
                Ok(stamp) => WriteResult::Done(stamp),
                Err(WriteError::ReadOnly) => WriteResult::ReadOnly {
                    stamp: system.stamp(&file).ok().flatten(),
                    overwrite,
                },
                Err(WriteError::Io(error)) => WriteResult::Failed(error.to_string()),
            }
        });
        cx.query(query.indicator(WorkIndicator::Saving), move |answer| {
            DiskMsg::Written {
                path: path.clone(),
                revision,
                state,
                answer,
            }
        });
    }

    /// Итог записи: отметка - тексту, отказ - всем; запись кончится, когда они это получат.
    fn written(
        &mut self,
        path: PathBuf,
        revision: u64,
        state: u64,
        answer: Answer<WriteResult>,
        cx: &mut Cx<Self>,
    ) {
        if let Some(own) = self.last_writes.get_mut(&path) {
            own.at = cx.now;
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
            Answer::Fresh(WriteResult::Refused) => {
                Some(Phrase::ChangedOutside(&path.display()).to_string())
            }
            Answer::Fresh(WriteResult::ReadOnly { stamp, overwrite }) => {
                self.ask_write_read_only(path.clone(), stamp, overwrite, cx);
                let (path, error) = (&path.display(), &t(UiText::FileIsReadOnly).to_lowercase());

                Some(Phrase::NotSaved { path, error }.to_string())
            }
            Answer::Fresh(WriteResult::Unencodable(sign)) => {
                self.ask_save_utf8(path.clone(), sign, cx);

                Some(Phrase::Unencodable(&path.display(), sign).to_string())
            }
            Answer::Fresh(WriteResult::Failed(error)) => {
                let (path, error) = (&path.display(), &error);

                Some(Phrase::NotSaved { path, error }.to_string())
            }
            Answer::Cached(_) | Answer::Failed => Some(NOTICE.into()),
        };
        let ended = DiskMsg::WriteEnded {
            path: path.clone(),
            revision,
        };
        if failure.is_some() {
            cx.emit(DiskEvent::Written { path, failure });
            cx.send(ended);
        } else {
            cx.send(ended);
            cx.emit(DiskEvent::Written { path, failure });
        }
    }

    /// Запись отказала, потому что файл `path` только для чтения: вопрос, писать ли поверх.
    fn ask_write_read_only(
        &mut self,
        path: PathBuf,
        disk_stamp: Option<FileStamp>,
        overwrite: Overwrite,
        cx: &mut Cx<Self>,
    ) {
        if cx.read::<Text>(&path).is_some() {
            let question = DiskConflict {
                cause: ConflictCause::ReadOnly { overwrite },
                disk_stamp,
                reload_revision: None,
            };
            self.conflicts.insert(path, question, cx);
        }
    }

    /// Замена в файлах `files`: каждый пишется своей работой, если с тех пор, как его прочли для
    /// замены, он тот же; у открытого с правками файл не трогается.
    fn replace_in_files(
        &mut self,
        files: Vec<PathBuf>,
        swap: &Arc<Replacement>,
        done: ReplaceSummary,
        cx: &mut Cx<Self>,
    ) {
        let (left, tally) = self.project_replace.get_or_insert_default();
        tally.count += done.count;
        tally.files += done.files;
        tally.failed.extend(done.failed);
        for path in files {
            if cx.read::<Text>(&path).is_some_and(|text| text.dirty) {
                let why = t(UiText::ChangedMeanwhile);
                tally.failed.push(swap.failure_message(&path, why));
                continue;
            }
            *left += 1;
            let (file, swap) = (path.clone(), swap.clone());
            let query = Query::new(WorkQueue::Writes, move |system| {
                system.replace_in_file(&file, &swap)
            });
            cx.query(query.indicator(WorkIndicator::Replacing), move |answer| {
                DiskMsg::FileReplaced {
                    path: path.clone(),
                    answer,
                }
            });
        }
        self.finish_replace(cx);
    }

    /// Файл `path` заменён или нет; открытый - проверяется на диске.
    fn file_replaced(
        &mut self,
        path: &PathBuf,
        answer: Answer<Result<usize, String>>,
        cx: &mut Cx<Self>,
    ) {
        if let Some((left, tally)) = &mut self.project_replace {
            *left = left.saturating_sub(1);
            match answer {
                Answer::Fresh(Ok(0)) => {}
                Answer::Fresh(Ok(count)) => {
                    tally.count += count;
                    tally.files += 1;
                }
                Answer::Fresh(Err(error)) => tally.failed.push(error),
                Answer::Cached(_) | Answer::Failed => {
                    tally.failed.push(format!("{}: {NOTICE}", path.display()));
                }
            }
        }
        self.check(path, cx);
        self.finish_replace(cx);
    }

    /// Заменены все файлы: итог.
    fn finish_replace(&mut self, cx: &mut Cx<Self>) {
        if let Some((_, tally)) = self.project_replace.take_if(|(left, _)| *left == 0) {
            cx.emit(DiskEvent::ReplaceFinished);
            cx.send(tally.status_message());
        }
    }

    /// Запись кончилась, если не начата следующая; затем проверка того, что сменилось за её время.
    fn write_ended(&mut self, path: PathBuf, revision: u64, cx: &mut Cx<Self>) {
        let this = |it: &PendingWriteState| it.revision == revision;
        if self.pending_writes.get(&path).is_some_and(this) {
            self.pending_writes.remove(&path, cx);
        }
        self.check(&path, cx);
    }
}

impl Component for Disk {
    const ID: ComponentId = ComponentId::Disk;
    const WATCHES: &'static [ViewTypeId] = &[
        ViewTypeId::Window,
        ViewTypeId::Project,
        ViewTypeId::ExpandedFolders,
        ViewTypeId::Text,
    ];
    type Msg = DiskMsg;
    type Event = DiskEvent;

    fn handle(&mut self, msg: DiskMsg, cx: &mut Cx<Self>) {
        match msg {
            DiskMsg::WatchEvent(WatchEvent::Paths(paths)) => self.handle_changes(paths, cx),
            DiskMsg::WatchEvent(WatchEvent::EventsLost) | DiskMsg::CheckEverything => {
                self.check_everything(cx)
            }
            DiskMsg::Checked {
                path,
                revision,
                answer,
            } => {
                if let Answer::Fresh(check) = answer {
                    self.checked(path, revision, check, cx);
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
            } => self.written(path, revision, state, answer, cx),
            DiskMsg::ReplaceInFiles { files, swap, done } => {
                self.replace_in_files(files, &swap, done, cx)
            }
            DiskMsg::FileReplaced { path, answer } => self.file_replaced(&path, answer, cx),
            DiskMsg::WriteEnded { path, revision } => self.write_ended(path, revision, cx),
            DiskMsg::Reloaded {
                path,
                revision,
                answer,
            } => self.reloaded(path, revision, answer, cx),
            DiskMsg::Encoding { at } => self.encoding_menu(at, cx),
            DiskMsg::EncodingAnswered { path, pick, answer } => {
                self.encoding_answered(path, pick, answer, cx)
            }
            DiskMsg::Reread {
                path,
                revision,
                answer,
            } => self.reread_done(path, revision, answer, cx),
            DiskMsg::Recheck(path) => self.check(&path, cx),
            DiskMsg::ChatTranscript { path, live: true } => {
                _ = self.active_transcripts.insert(path)
            }
            DiskMsg::ChatTranscript { path, live: false } => {
                _ = self.active_transcripts.remove(&path)
            }
            DiskMsg::Settings(SettingsWrite { file, values }, responder) => {
                let write = move |system: &dyn System| system.write_settings(&file, &values);
                let query =
                    Query::new(WorkQueue::Writes, write).indicator(WorkIndicator::SavingSettings);
                cx.answer_with_query(responder, query, |answer| match answer {
                    Answer::Fresh(written) => written,
                    Answer::Cached(_) | Answer::Failed => Err(NOTICE.into()),
                });
            }
            DiskMsg::Withdrawn(_) => {}
        }
    }

    /// Сброшенный `Texts` мог не получить итог: полная проверка. Стенограммы чатов сброшенного
    /// `ClaudeChats` снова проверяются на диске.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::ComponentPanicked(ComponentId::Texts)) => {
                self.full_check_at = Some(cx.now);
                self.forget_reloads(cx);
            }
            Event::Exec(ExecEvent::ComponentPanicked(ComponentId::ClaudeChats)) => {
                self.active_transcripts.clear()
            }
            _ => {}
        }
    }

    fn changed(&mut self, key: &ViewId, cx: &mut Cx<Self>) {
        match key {
            ViewId::Window(()) => {
                let focused = cx.read::<Window>(&()).is_some_and(|window| window.focused);
                let was = std::mem::replace(&mut self.focused, focused);
                if focused && !was {
                    self.check_open_files(cx);
                }
            }
            ViewId::Project(()) | ViewId::ExpandedFolders(()) => self.update_watches(cx),
            ViewId::Text(path) => {
                let text = cx.read::<Text>(path);
                let heard = path
                    .parent()
                    .is_some_and(|dir| self.folder_watches.contains_key(dir));
                if text.is_none() || !heard {
                    self.update_watches(cx);
                }
                let solved = |asked: &DiskConflict| {
                    text.is_none_or(|text| match asked.cause {
                        ConflictCause::ForeignChange => text.disk == asked.disk_stamp,
                        ConflictCause::ReadOnly { .. } => !text.dirty,
                    })
                };
                // Взято не то, что видела проверка: файл сменился, пока его читали.
                let passed = |asked: &DiskConflict| {
                    asked.disk_stamp.is_some() && text.is_some_and(|text| !text.dirty)
                };
                if self.conflicts.get(path).is_some_and(solved) {
                    self.conflicts.remove(path, cx);
                } else if self.conflicts.get(path).is_some_and(passed) {
                    self.check(path, cx);
                }
                if text.is_none() {
                    self.unreadable.remove(path);
                    if let Some(own) = self.last_writes.get_mut(path) {
                        own.content = None;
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
        let (Some(asked), Some(text)) = (self.conflicts.get(&path), cx.read::<Text>(&path)) else {
            return;
        };
        let cause = asked.cause;
        let choices = choices(cause, asked.disk_stamp.is_none(), text.dirty);
        match choices.get(choice) {
            Some((ConflictChoice::KeepMine, _)) => {
                cx.cancel(RequestSlot::for_file(RELOAD, &path));
                self.conflicts.remove(&path, cx);
                cx.send(TextsMsg::Save {
                    paths: vec![path],
                    overwrite: Overwrite {
                        foreign_change: true,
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

    /// Слежка, вопросы, свои изменения и счёт замены, чьи файлы ещё пишутся, остаются; изменения
    /// пачки, которая запаниковала, потеряны - полная проверка.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Disk {
            folder_watches: std::mem::take(&mut self.folder_watches),
            conflicts: std::mem::take(&mut self.conflicts),
            last_writes: std::mem::take(&mut self.last_writes),
            project_replace: self.project_replace.take(),
            full_check_at: Some(cx.now),
            focused: self.focused,
            active_transcripts: std::mem::take(&mut self.active_transcripts),
            ..Disk::default()
        };
        self.forget_reloads(cx);
    }
}

/// Файл настроек пишется той же очередью работ, что тексты: запись вкладки файла и запись
/// значений не затирают одна другую.
impl Service for Disk {
    type Question = SettingsWrite;
    type Reply = Result<String, String>;

    fn question_msg(settings: SettingsWrite, responder: Responder<Disk>) -> DiskMsg {
        DiskMsg::Settings(settings, responder)
    }

    fn withdrawn_msg(id: QuestionId) -> DiskMsg {
        DiskMsg::Withdrawn(id)
    }
}
