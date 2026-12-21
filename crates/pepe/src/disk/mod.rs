//! Файлы открытых текстов на диске: чужие перемены, запись, вопросы о перемене.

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
use pepe_lib::infra::guard::NOTICE;
use pepe_ui::text::{Phrase, Text as Label, t};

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
    system::{DiskStamp, Replacement, System, WatchEvent},
    texts::{
        msg::TextsMsg,
        view::{Text, TextView},
    },
};
use check::compare;
use msg::{Check, DiskEvent, DiskMsg, Settings, Tally, Written};
use view::PendingWrite;

/// Сколько после записи файла его перемены считаются своими.
const OWN: Duration = Duration::from_secs(2);

const SWEEP_DEADLINE: &str = "полная сверка";

/// Запись файла.
struct Pending {
    revision: u64,
}

/// Вопрос о файле.
struct Asked {
    /// Отметка, которую увидела последняя сверка; `None` - файла нет.
    seen: Option<DiskStamp>,
    /// Ревизия текста, вместо которого читается файл с диска.
    taking: Option<u64>,
}

/// Содержимое текста: снимок и номер состояния в истории правок.
#[derive(Clone)]
struct Content {
    snapshot: Snapshot,
    state: u64,
}

/// Своя запись файла.
struct Own {
    at: Instant,
    /// Последнее записанное; с текстом забыто.
    last: Option<Content>,
}

#[derive(Default)]
pub struct Disk {
    /// Слежки по каталогам: корень проекта, раскрытые в дереве и каталоги открытых текстов.
    watch: BTreeMap<PathBuf, Subscription>,
    /// Вопросы о переменах, по одному на путь.
    asked: TrackedMap<Asked>,
    writing_now: TrackedMap<Pending>,
    own: HashMap<PathBuf, Own>,
    /// Отметки, с которыми файл прочесть не удалось.
    unread: HashMap<PathBuf, DiskStamp>,
    /// Замена по проекту: сколько файлов впереди и что сделано.
    swapping: Option<(usize, Tally)>,
    /// Срок полной сверки.
    sweep: Option<Instant>,
    /// Клавиши были у окна.
    focused: bool,
    /// Где встаёт меню кодировки: у неё в строке статуса.
    anchor: Option<Point>,
    /// Стенограммы идущих чатов.
    live: BTreeSet<PathBuf>,
}

views_from_state! { Disk {
    writing_now: Pending[path: PathBuf] => { PendingWrite(path) }
    asked: Asked[path: PathBuf] => { FileQuestion((ComponentId::Disk, path)) }
} }

impl ComputeView<PendingWrite> for Pending {
    fn compute_view(&self, _: &PathBuf, _: &mut TrackingReader) -> u64 {
        self.revision
    }
}

#[derive(Clone, Copy)]
enum Choice {
    /// Записать свой текст поверх.
    Mine,
    Take,
    Close,
}

/// Варианты вопроса: файла нет (`gone`), в тексте правки (`dirty`).
fn choices(gone: bool, dirty: bool) -> &'static [(Choice, Label)] {
    match (gone, dirty) {
        (false, _) => &[
            (Choice::Mine, Label::WriteMine),
            (Choice::Take, Label::TakeFromDisk),
        ],
        (true, true) => &[
            (Choice::Mine, Label::SaveAgain),
            (Choice::Close, Label::CloseTab),
        ],
        (true, false) => &[(Choice::Close, Label::CloseTab)],
    }
}

impl ComputeView<FileQuestion> for Asked {
    fn compute_view(&self, path: &PathBuf, seen: &mut TrackingReader) -> FileQuestionView {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let gone = self.seen.is_none();
        let title = match gone {
            true => Label::FileDeletedFromDisk,
            false => Label::FileChangedOnDisk,
        };
        let dirty = seen.read::<Text>(path).is_some_and(|text| text.dirty);
        let choices = choices(gone, dirty);
        let text = match (gone, dirty) {
            (false, true) => Label::ChangedWithEdits,
            (false, false) => Label::ChangedNoEdits,
            (true, true) => Label::DeletedWithEdits,
            (true, false) => Label::DeletedTabCloses,
        };

        FileQuestionView {
            title: t(title).into(),
            name: name.into_owned(),
            text: t(text).into(),
            options: choices.iter().map(|(_, label)| t(*label).into()).collect(),
            primary: choices.len() - 1,
            shown: path.clone(),
        }
    }
}

/// Слежка за каталогом.
struct Watch(PathBuf);

impl SubscriptionSource for Watch {
    type Item = WatchEvent;

    fn open(self, world: &dyn System, feed: SubscriptionSender<WatchEvent>) {
        world.watch(self.0, feed);
    }
}

/// Записанное - той же истории правок, что у текста: он с тех пор не перечитан.
fn of(text: &TextView) -> impl Fn(&Content) -> bool {
    let loaded = text.loaded;

    move |it| it.snapshot.revision() >= loaded
}

/// Места работ о файле.
const CHECK: &str = "check";
const TAKE: &str = "take";

impl Disk {
    /// Запись снимка. Файла нет - он создаётся. Отметка на диске не та, что знает текст, - чужое
    /// не затирается, если там не прежняя своя запись; не узнать, что там, - отказ.
    fn write(&mut self, snapshot: Snapshot, state: u64, over: bool, cx: &mut Cx<Self>) {
        let (path, revision) = (snapshot.path().to_owned(), snapshot.revision());
        let last = Some(Content {
            snapshot: snapshot.clone(),
            state,
        });
        let own = Own { at: cx.now, last };
        let before = self.own.insert(path.clone(), own).and_then(|it| it.last);
        self.writing_now
            .insert(path.clone(), Pending { revision }, cx);
        let text = cx.read::<Text>(&path);
        let before = before.filter(|it| text.is_some_and(|text| of(text)(it)));
        let known = text.and_then(|text| text.disk).filter(|_| !over);
        let file = path.clone();
        let query = Query::new(WorkQueue::Writes, move |world| {
            let ours = || {
                let check = compare(world, &file, before.as_slice());

                matches!(check, Check::Ours { .. } | Check::Gone)
            };
            match known.map(|known| (known, world.stamp(&file))) {
                Some((_, Err(error))) => return Written::Failed(error.to_string()),
                Some((known, Ok(Some(now)))) if now != known && !ours() => return Written::Refused,
                _ => {}
            }
            if let Some(sign) = snapshot.unencodable() {
                return Written::Unencodable(sign);
            }
            let written = world.write(&snapshot);

            written.map_or_else(|it| Written::Failed(it.to_string()), Written::Done)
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
        answer: Answer<Written>,
        cx: &mut Cx<Self>,
    ) {
        if let Some(own) = self.own.get_mut(&path) {
            own.at = cx.now;
        }
        let failure = match answer {
            Answer::Fresh(Written::Done(stamp)) => {
                let path = path.clone();
                cx.send(TextsMsg::Saved {
                    path,
                    revision,
                    state,
                    stamp: Some(stamp),
                });

                None
            }
            Answer::Fresh(Written::Refused) => {
                Some(Phrase::ChangedOutside(&path.display()).to_string())
            }
            Answer::Fresh(Written::Unencodable(sign)) => {
                self.unencodable(path.clone(), sign, cx);

                Some(Phrase::Unencodable(&path.display(), sign).to_string())
            }
            Answer::Fresh(Written::Failed(error)) => {
                let (path, error) = (&path.display(), &error);

                Some(Phrase::NotSaved { path, error }.to_string())
            }
            Answer::Cached(_) | Answer::Failed => Some(NOTICE.into()),
        };
        let ended = DiskMsg::Ended {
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

    /// Замена в файлах `files`: каждый пишется своей работой, если с тех пор, как его прочли для
    /// замены, он тот же; у открытого с правками файл не трогается.
    fn swap(
        &mut self,
        files: Vec<PathBuf>,
        swap: &Arc<Replacement>,
        done: Tally,
        cx: &mut Cx<Self>,
    ) {
        let (left, tally) = self.swapping.get_or_insert_default();
        tally.count += done.count;
        tally.files += done.files;
        tally.failed.extend(done.failed);
        for path in files {
            if cx.read::<Text>(&path).is_some_and(|text| text.dirty) {
                let why = t(Label::ChangedMeanwhile);
                tally.failed.push(swap.failure_message(&path, why));
                continue;
            }
            *left += 1;
            let (file, swap) = (path.clone(), swap.clone());
            let query = Query::new(WorkQueue::Writes, move |world| {
                world.replace_in_file(&file, &swap)
            });
            cx.query(query.indicator(WorkIndicator::Replacing), move |answer| {
                DiskMsg::Swapped {
                    path: path.clone(),
                    answer,
                }
            });
        }
        self.swaps_end(cx);
    }

    /// Файл `path` заменён или нет; открытый - сверяется.
    fn swapped(
        &mut self,
        path: &PathBuf,
        answer: Answer<Result<usize, String>>,
        cx: &mut Cx<Self>,
    ) {
        if let Some((left, tally)) = &mut self.swapping {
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
        self.swaps_end(cx);
    }

    /// Заменены все файлы: итог.
    fn swaps_end(&mut self, cx: &mut Cx<Self>) {
        if let Some((_, tally)) = self.swapping.take_if(|(left, _)| *left == 0) {
            cx.emit(DiskEvent::Swapped);
            cx.send(tally.said());
        }
    }

    /// Запись кончилась, если не начата следующая; затем сверка с тем, что сменилось за её время.
    fn ended(&mut self, path: PathBuf, revision: u64, cx: &mut Cx<Self>) {
        let this = |it: &Pending| it.revision == revision;
        if self.writing_now.get(&path).is_some_and(this) {
            self.writing_now.remove(&path, cx);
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
            DiskMsg::Seen(WatchEvent::Paths(paths)) => self.seen(paths, cx),
            DiskMsg::Seen(WatchEvent::EventsLost) | DiskMsg::Sweep => self.sweep(cx),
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
                over,
            } => self.write(snapshot, state, over, cx),
            DiskMsg::Written {
                path,
                revision,
                state,
                answer,
            } => self.written(path, revision, state, answer, cx),
            DiskMsg::Swap { files, swap, done } => self.swap(files, &swap, done, cx),
            DiskMsg::Swapped { path, answer } => self.swapped(&path, answer, cx),
            DiskMsg::Ended { path, revision } => self.ended(path, revision, cx),
            DiskMsg::Taken {
                path,
                revision,
                answer,
            } => self.taken(path, revision, answer, cx),
            DiskMsg::Encoding { at } => self.encoding_menu(at, cx),
            DiskMsg::Picked { path, pick, answer } => self.picked(path, pick, answer, cx),
            DiskMsg::Reread {
                path,
                revision,
                answer,
            } => self.reread_done(path, revision, answer, cx),
            DiskMsg::Recheck(path) => self.check(&path, cx),
            DiskMsg::Live { path, live: true } => _ = self.live.insert(path),
            DiskMsg::Live { path, live: false } => _ = self.live.remove(&path),
            DiskMsg::Settings(Settings { file, values }, asker) => {
                let write = move |world: &dyn System| world.write_settings(&file, &values);
                let query =
                    Query::new(WorkQueue::Writes, write).indicator(WorkIndicator::SavingSettings);
                cx.answer_with_query(asker, query, |answer| match answer {
                    Answer::Fresh(written) => written,
                    Answer::Cached(_) | Answer::Failed => Err(NOTICE.into()),
                });
            }
            DiskMsg::Withdrawn(_) => {}
        }
    }

    /// Сброшенный `Texts` мог не получить итог: полная сверка. Стенограммы чатов сброшенного
    /// `Talk` снова сверяются с диском.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        match event {
            Event::Exec(ExecEvent::ComponentPanicked(ComponentId::Texts)) => {
                self.sweep = Some(cx.now);
                self.forget_taking(cx);
            }
            Event::Exec(ExecEvent::ComponentPanicked(ComponentId::ClaudeChats)) => {
                self.live.clear()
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
                    self.check_all(cx);
                }
            }
            ViewId::Project(()) | ViewId::ExpandedFolders(()) => self.listen(cx),
            ViewId::Text(path) => {
                let text = cx.read::<Text>(path);
                let heard = path
                    .parent()
                    .is_some_and(|dir| self.watch.contains_key(dir));
                if text.is_none() || !heard {
                    self.listen(cx);
                }
                let solved = |asked: &Asked| text.is_none_or(|text| text.disk == asked.seen);
                // Взято не то, что видела сверка: файл сменился, пока его читали.
                let passed =
                    |asked: &Asked| asked.seen.is_some() && text.is_some_and(|text| !text.dirty);
                if self.asked.get(path).is_some_and(solved) {
                    self.asked.remove(path, cx);
                } else if self.asked.get(path).is_some_and(passed) {
                    self.check(path, cx);
                }
                if text.is_none() {
                    self.unread.remove(path);
                    if let Some(own) = self.own.get_mut(path) {
                        own.last = None;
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
        let (Some(asked), Some(text)) = (self.asked.get(&path), cx.read::<Text>(&path)) else {
            return;
        };
        let choices = choices(asked.seen.is_none(), text.dirty);
        match choices.get(choice) {
            Some((Choice::Mine, _)) => {
                cx.cancel(RequestSlot::for_file(TAKE, &path));
                self.asked.remove(&path, cx);
                cx.send(TextsMsg::Save {
                    paths: vec![path],
                    over: true,
                });
            }
            Some((Choice::Take, _)) => self.take(path, cx),
            Some((Choice::Close, _)) => cx.send(TextsMsg::Drop { paths: vec![path] }),
            None => {}
        }
    }

    fn next_deadline(&self, _: Instant, _: &ViewReader) -> Option<Deadline> {
        self.sweep.map(|at| Deadline {
            at,
            redraw: RedrawNeed::Nothing,
            name: SWEEP_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.sweep.take().is_some() {
            self.sweep(cx);
        }
    }

    /// Слежка, вопросы, свои записи и счёт замены, чьи файлы ещё пишутся, остаются; перемены упавшей пачки потеряны - полная сверка.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Disk {
            watch: std::mem::take(&mut self.watch),
            asked: std::mem::take(&mut self.asked),
            own: std::mem::take(&mut self.own),
            swapping: self.swapping.take(),
            sweep: Some(cx.now),
            focused: self.focused,
            live: std::mem::take(&mut self.live),
            ..Disk::default()
        };
        self.forget_taking(cx);
    }
}

/// Файл настроек пишется той же полосой, что тексты: запись вкладки файла и запись значений
/// не затирают одна другую.
impl Service for Disk {
    type Question = Settings;
    type Reply = Result<String, String>;

    fn question_msg(settings: Settings, asker: Responder<Disk>) -> DiskMsg {
        DiskMsg::Settings(settings, asker)
    }

    fn withdrawn_msg(id: QuestionId) -> DiskMsg {
        DiskMsg::Withdrawn(id)
    }
}
