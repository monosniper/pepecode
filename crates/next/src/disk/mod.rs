//! Файлы открытых текстов на диске: чужие перемены, запись, вопросы о перемене.

mod encoding;
pub mod msg;
pub mod view;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use pepe_core::Snapshot;
use pepe_lib::{diag::COPY, files::disk::save::is_temporary, infra::guard::NOTICE};
use pepe_ui::text::{Phrase, Text as Label, t};

use crate::{
    exec::{
        AskId, Asker, Component, Cx, Due, Event, ExecEvent, Family, Frames, KeyRef, Part, Reader,
        Seen, Service, Tracked, View, feeds,
        input::Input,
        view::{AreaId, Point, Project, Sign, Standing, StandingView, Window},
        work::{Answer, Feed, Lane, Query, Slot, Stream, Sub},
    },
    files::view::Folders,
    status::msg::StatusMsg,
    texts::{
        msg::TextsMsg,
        view::{Text, TextView},
    },
    world::{Change, DiskStamp, Swap, Watched, World},
};
use msg::{Check, DiskEvent, DiskMsg, Settings, Tally, Written};
use view::Writing;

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
    watch: BTreeMap<PathBuf, Sub>,
    /// Вопросы о переменах, по одному на путь.
    asked: Tracked<Asked>,
    writing_now: Tracked<Pending>,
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

feeds! { Disk {
    writing_now: Pending[path: PathBuf] => { Writing(path) }
    asked: Asked[path: PathBuf] => { Standing((Part::Disk, path)) }
} }

impl View<Writing> for Pending {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> u64 {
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

impl View<Standing> for Asked {
    fn view(&self, path: &PathBuf, seen: &mut Reader) -> StandingView {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let gone = self.seen.is_none();
        let title = match gone {
            true => Label::FileDeletedFromDisk,
            false => Label::FileChangedOnDisk,
        };
        let dirty = seen.see::<Text>(path).is_some_and(|text| text.dirty);
        let choices = choices(gone, dirty);
        let text = match (gone, dirty) {
            (false, true) => Label::ChangedWithEdits,
            (false, false) => Label::ChangedNoEdits,
            (true, true) => Label::DeletedWithEdits,
            (true, false) => Label::DeletedTabCloses,
        };

        StandingView {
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

impl Stream for Watch {
    type Item = Watched;

    fn open(self, world: &dyn World, feed: Feed<Watched>) {
        world.watch(self.0, feed);
    }
}

/// Читает файл и сравнивает с `contents`.
fn compare(world: &dyn World, path: &Path, contents: &[Content]) -> Check {
    let stamp = match world.stamp(path) {
        Ok(Some(stamp)) => stamp,
        Ok(None) => return Check::Gone,
        Err(_) => return Check::Unknown,
    };
    let wanted = contents.first().map(|it| it.snapshot.encoding());
    let (buffer, stamp) = match world.read(path, wanted) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Check::Gone,
        Err(error) => {
            let error = Some(error.to_string());

            return Check::Unread { stamp, error };
        }
    };
    let mut ours = contents.iter();
    match ours.find(|it| buffer.same_as(&it.snapshot)) {
        Some(Content { snapshot, state }) => Check::Ours {
            revision: snapshot.revision(),
            state: *state,
            stamp,
        },
        None => Check::Other { buffer, stamp },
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
    /// Нынешний текст и последнее записанное файла.
    fn contents(&self, path: &PathBuf, text: &TextView) -> Vec<Content> {
        let now = Content {
            snapshot: text.snapshot.clone(),
            state: text.state,
        };
        let own = self.own.get(path).and_then(|own| own.last.clone());

        [now].into_iter().chain(own.filter(of(text))).collect()
    }

    /// Сверяет открытый файл с диском; пишущийся сверит конец записи. Файл, который с этой
    /// отметкой не прочесть, снова не читается.
    fn check(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(path) else {
            return;
        };
        if self.writing_now.get(path).is_some() || self.live.contains(path) {
            return;
        }
        let (known, unread) = (text.disk, self.unread.get(path).copied());
        let (contents, revision) = (self.contents(path, text), text.revision());
        let (path, file) = (path.clone(), path.clone());
        let slot = Slot::of(CHECK, &path);
        let query = Query::new(Lane::Reads, move |world| match world.stamp(&file) {
            Ok(stamp) if stamp == known => Check::Same(stamp),
            Ok(Some(stamp)) if Some(stamp) == unread => Check::Unread { stamp, error: None },
            _ => compare(world, &file, &contents),
        });
        cx.query(query.at(slot), move |answer| DiskMsg::Checked {
            path: path.clone(),
            revision,
            answer,
        });
    }

    /// Пути сменились: о чужих - событие; сверка открытых.
    fn seen(&mut self, mut changes: Vec<Change>, cx: &mut Cx<Self>) {
        let transient = |name: &std::ffi::OsStr| {
            is_temporary(name) || name.as_encoded_bytes().starts_with(COPY.as_bytes())
        };
        changes.retain(|it| !it.path.file_name().is_some_and(transient));
        let now = cx.now;
        let recent = |own: &Own| now - own.at < OWN;
        self.own.retain(|_, own| recent(own) || own.last.is_some());
        let foreign = |it: &&Change| !self.own.get(&it.path).is_some_and(recent);
        let foreign: Vec<&Change> = changes.iter().filter(foreign).collect();
        if !foreign.is_empty() {
            let moved = foreign.iter().filter(|it| it.presence);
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
    fn listen(&mut self, cx: &mut Cx<Self>) {
        let root = cx.see::<Project>(&());
        let folders = cx.see::<Folders>(&()).into_iter().flatten();
        let parents = cx.ids::<Text>().filter_map(|path| path.parent());
        let dirs = root.into_iter().chain(folders).map(PathBuf::as_path);
        let dirs = dirs
            .chain(parents)
            .filter(|dir| !dir.as_os_str().is_empty());
        let wanted: BTreeSet<&Path> = dirs.collect();
        self.watch.retain(|dir, _| wanted.contains(&**dir));
        for dir in wanted {
            if !self.watch.contains_key(dir) {
                let sub = cx.subscribe(Watch(dir.to_owned()), DiskMsg::Seen);
                self.watch.insert(dir.to_owned(), sub);
            }
        }
    }

    /// Сменилось что угодно: об этом - событие; сверка всех открытых.
    fn sweep(&mut self, cx: &mut Cx<Self>) {
        cx.emit(DiskEvent::Changed {
            paths: Vec::new(),
            moved: Vec::new(),
            all: true,
        });
        self.check_all(cx);
    }

    fn check_all(&mut self, cx: &mut Cx<Self>) {
        for path in cx.ids::<Text>() {
            self.check(path, cx);
        }
    }

    /// Итог сверки - против нынешней отметки текста, а не той, с которой сверяли. Не узнать,
    /// есть ли файл, - всё остаётся как есть.
    fn checked(&mut self, path: PathBuf, revision: u64, check: Check, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(&path) else {
            return;
        };
        if self.writing_now.get(&path).is_some() {
            return;
        }
        let seen = match &check {
            Check::Unknown => return,
            Check::Same(stamp) => *stamp,
            Check::Gone => None,
            Check::Ours { stamp, .. }
            | Check::Other { stamp, .. }
            | Check::Unread { stamp, .. } => Some(*stamp),
        };
        if seen == text.disk {
            self.asked.remove(&path, cx);
            return;
        }
        if let Some(asked) = self.asked.get_mut(&path, cx) {
            asked.seen = seen;
        }
        match check {
            // Текст с тех пор взял другую отметку.
            Check::Same(_) => self.check(&path, cx),
            Check::Unknown => {}
            Check::Gone => self.ask(path, seen, cx),
            Check::Other { .. } if text.dirty => self.ask(path, seen, cx),
            Check::Ours { .. } | Check::Other { .. } => self.accept(path, revision, check, cx),
            Check::Unread { stamp, error } => {
                self.unread.insert(path.clone(), stamp);
                if text.dirty {
                    return self.ask(path, seen, cx);
                }
                self.asked.remove(&path, cx);
                if let Some(error) = error {
                    let (path, error) = (&path.display(), &error);
                    cx.to(StatusMsg::Fail(Phrase::NotRead { path, error }.to_string()));
                }
            }
        }
    }

    /// Прочитанное - тексту; о другом тексте - сверка заново, как и о том, чего не прочесть.
    fn accept(&mut self, path: PathBuf, asked: u64, check: Check, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(&path) else {
            return;
        };
        match check {
            Check::Ours {
                revision,
                state,
                stamp,
            } if revision >= text.loaded => cx.to(TextsMsg::Saved {
                path,
                revision,
                state,
                stamp: Some(stamp),
            }),
            // Текст остаётся: в файле больше не текст.
            Check::Other { buffer, stamp } if text.supported && !buffer.is_supported() => {
                let said = Phrase::NoLongerText(&path.display()).to_string();
                self.unread.insert(path, stamp);
                cx.to(StatusMsg::Show(said));
            }
            Check::Other { buffer, stamp } if text.revision() == asked => {
                cx.to(TextsMsg::Reload {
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
    fn ask(&mut self, path: PathBuf, seen: Option<DiskStamp>, cx: &mut Cx<Self>) {
        if self.asked.get(&path).is_none() {
            let taking = None;
            self.asked.insert(path, Asked { seen, taking }, cx);
        }
    }

    /// Читает файл, чтобы заменить им текст; вопрос стоит, пока текст не взял прочитанное, а
    /// чтение одно.
    fn take(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(&path) else {
            return;
        };
        let (contents, revision) = (self.contents(&path, text), text.revision());
        let Some(asked) = self.asked.get_mut(&path, cx) else {
            return;
        };
        if asked.taking.is_some() {
            return;
        }
        asked.taking = Some(revision);
        let file = path.clone();
        let slot = Slot::of(TAKE, &path);
        let query = Query::new(Lane::Reads, move |world| compare(world, &file, &contents));
        cx.query(query.at(slot), move |answer| DiskMsg::Taken {
            path: path.clone(),
            revision,
            answer,
        });
    }

    /// Чтение вместо текста кончилось, чем бы ни кончилось.
    fn taken(&mut self, path: PathBuf, revision: u64, answer: Answer<Check>, cx: &mut Cx<Self>) {
        let Some(asked) = self.asked.get_mut(&path, cx) else {
            return;
        };
        if asked.taking.take() != Some(revision) || self.writing_now.get(&path).is_some() {
            return;
        }
        let Answer::Fresh(check) = answer else {
            return cx.to(StatusMsg::Fail(NOTICE.into()));
        };
        if let Check::Unread {
            error: Some(error), ..
        } = &check
        {
            cx.to(StatusMsg::Fail(format!("{}: {error}", path.display())));
        }
        self.accept(path, revision, check, cx);
    }

    /// Прочитанного вместо текста никто не ждёт.
    fn forget_taking(&mut self, cx: &mut Cx<Self>) {
        for path in self.asked.ids() {
            if let Some(asked) = self.asked.get_mut(&path, cx) {
                asked.taking = None;
            }
        }
    }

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
        let text = cx.see::<Text>(&path);
        let before = before.filter(|it| text.is_some_and(|text| of(text)(it)));
        let known = text.and_then(|text| text.disk).filter(|_| !over);
        let file = path.clone();
        let query = Query::new(Lane::Writes, move |world| {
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
        cx.query(query.sign(Sign::Saving), move |answer| DiskMsg::Written {
            path: path.clone(),
            revision,
            state,
            answer,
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
                cx.to(TextsMsg::Saved {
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
            cx.to(ended);
        } else {
            cx.to(ended);
            cx.emit(DiskEvent::Written { path, failure });
        }
    }

    /// Замена в файлах `files`: каждый пишется своей работой, если с тех пор, как его прочли для
    /// замены, он тот же; у открытого с правками файл не трогается.
    fn swap(&mut self, files: Vec<PathBuf>, swap: &Arc<Swap>, done: Tally, cx: &mut Cx<Self>) {
        let (left, tally) = self.swapping.get_or_insert_default();
        tally.count += done.count;
        tally.files += done.files;
        tally.failed.extend(done.failed);
        for path in files {
            if cx.see::<Text>(&path).is_some_and(|text| text.dirty) {
                let why = t(Label::ChangedMeanwhile);
                tally.failed.push(swap.refused(&path, why));
                continue;
            }
            *left += 1;
            let (file, swap) = (path.clone(), swap.clone());
            let query = Query::new(Lane::Writes, move |world| world.swap(&file, &swap));
            cx.query(query.sign(Sign::Replacing), move |answer| {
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
            cx.to(tally.said());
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
    const PART: Part = Part::Disk;
    const WATCHES: &'static [Family] = &[
        Family::Window,
        Family::Project,
        Family::Folders,
        Family::Text,
    ];
    type Msg = DiskMsg;
    type Event = DiskEvent;

    fn handle(&mut self, msg: DiskMsg, cx: &mut Cx<Self>) {
        match msg {
            DiskMsg::Seen(Watched::Paths(paths)) => self.seen(paths, cx),
            DiskMsg::Seen(Watched::Lost) | DiskMsg::Sweep => self.sweep(cx),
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
                let write = move |world: &dyn World| world.settings(&file, &values);
                let query = Query::new(Lane::Writes, write).sign(Sign::SavingSettings);
                cx.relay(asker, query, |answer| match answer {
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
            Event::Exec(ExecEvent::Failed(Part::Texts)) => {
                self.sweep = Some(cx.now);
                self.forget_taking(cx);
            }
            Event::Exec(ExecEvent::Failed(Part::Talk)) => self.live.clear(),
            _ => {}
        }
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Window(()) => {
                let focused = cx.see::<Window>(&()).is_some_and(|window| window.focused);
                let was = std::mem::replace(&mut self.focused, focused);
                if focused && !was {
                    self.check_all(cx);
                }
            }
            KeyRef::Project(()) | KeyRef::Folders(()) => self.listen(cx),
            KeyRef::Text(path) => {
                let text = cx.see::<Text>(path);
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
        let Input::Chosen {
            key: (_, path),
            choice,
        } = input
        else {
            return;
        };
        let (Some(asked), Some(text)) = (self.asked.get(&path), cx.see::<Text>(&path)) else {
            return;
        };
        let choices = choices(asked.seen.is_none(), text.dirty);
        match choices.get(choice) {
            Some((Choice::Mine, _)) => {
                cx.cancel(Slot::of(TAKE, &path));
                self.asked.remove(&path, cx);
                cx.to(TextsMsg::Save {
                    paths: vec![path],
                    over: true,
                });
            }
            Some((Choice::Take, _)) => self.take(path, cx),
            Some((Choice::Close, _)) => cx.to(TextsMsg::Drop { paths: vec![path] }),
            None => {}
        }
    }

    fn next_deadline(&self, _: Instant, _: &Seen) -> Option<Due> {
        self.sweep.map(|at| Due {
            at,
            frames: Frames::No,
            why: SWEEP_DEADLINE,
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

    fn asked(settings: Settings, asker: Asker<Disk>) -> DiskMsg {
        DiskMsg::Settings(settings, asker)
    }

    fn withdrawn(id: AskId) -> DiskMsg {
        DiskMsg::Withdrawn(id)
    }
}
