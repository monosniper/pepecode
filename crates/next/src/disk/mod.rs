//! Файлы открытых текстов на диске: чужие перемены, запись, вопросы о перемене.

pub mod msg;
pub mod view;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::Snapshot;
use pepe_ui::text::{Text as Label, t};

use crate::{
    exec::{
        Component, Cx, Due, Event, ExecEvent, Family, KeyRef, Part, Reader, Tracked, View, feeds,
        input::Input,
        view::{AreaId, Project, Standing, StandingView},
        work::{Answer, Feed, Lane, Query, Slot, Stream, Sub},
    },
    texts::{
        msg::TextsMsg,
        view::{Text, TextView},
    },
    world::{DiskStamp, World},
};
use msg::{Check, DiskEvent, DiskMsg, Written};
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
    watch: Option<(PathBuf, Sub)>,
    /// Вопросы о переменах, по одному на путь.
    asked: Tracked<Asked>,
    writing_now: Tracked<Pending>,
    own: HashMap<PathBuf, Own>,
    /// Отметки, с которыми файл прочесть не удалось.
    unread: HashMap<PathBuf, DiskStamp>,
    /// Срок полной сверки.
    sweep: Option<Instant>,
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

        StandingView {
            title: format!("{}: {name}", t(title)),
            options: choices.iter().map(|(_, label)| t(*label).into()).collect(),
            primary: choices.len() - 1,
            shown: path.clone(),
        }
    }
}

struct Watch(PathBuf);

impl Stream for Watch {
    type Item = Vec<PathBuf>;

    fn open(self, world: &dyn World, feed: Feed<Vec<PathBuf>>) {
        world.watch(self.0, feed);
    }
}

/// Читает файл и сравнивает с `contents`.
fn compare(world: &dyn World, path: &Path, contents: &[Content]) -> Check {
    let Some(stamp) = world.stamp(path) else {
        return Check::Gone;
    };
    let wanted = contents.first().map(|it| it.snapshot.encoding());
    let Ok((buffer, read)) = world.read(path, wanted) else {
        return Check::Unread(stamp);
    };
    let stamp = read.unwrap_or(stamp);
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
        if self.writing_now.get(path).is_some() {
            return;
        }
        let (known, unread) = (text.disk, self.unread.get(path).copied());
        let (contents, revision) = (self.contents(path, text), text.revision());
        let (path, file) = (path.clone(), path.clone());
        let slot = Slot::of(CHECK, &path);
        let query = Query::new(Lane::Reads, move |world| match world.stamp(&file) {
            stamp if stamp == known => Check::Same(stamp),
            Some(stamp) if Some(stamp) == unread => Check::Unread(stamp),
            _ => compare(world, &file, &contents),
        });
        cx.query(query.at(slot), move |answer| DiskMsg::Checked {
            path: path.clone(),
            revision,
            answer,
        });
    }

    /// Пути сменились: о чужих - событие; сверка открытых.
    fn seen(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        let now = cx.now;
        let recent = |own: &Own| now - own.at < OWN;
        self.own.retain(|_, own| recent(own) || own.last.is_some());
        let foreign = |path: &&PathBuf| !self.own.get(*path).is_some_and(recent);
        let foreign: Vec<PathBuf> = paths.iter().filter(foreign).cloned().collect();
        if !foreign.is_empty() {
            cx.emit(DiskEvent::Changed {
                paths: foreign,
                all: false,
            });
        }
        for path in &paths {
            self.check(path, cx);
        }
    }

    /// Итог сверки - против нынешней отметки текста, а не той, с которой сверяли.
    fn checked(&mut self, path: PathBuf, revision: u64, check: Check, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(&path) else {
            return;
        };
        if self.writing_now.get(&path).is_some() {
            return;
        }
        let seen = match &check {
            Check::Same(stamp) => *stamp,
            Check::Gone => None,
            Check::Ours { stamp, .. } | Check::Other { stamp, .. } | Check::Unread(stamp) => {
                Some(*stamp)
            }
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
            Check::Gone => self.ask(path, seen, cx),
            Check::Other { .. } if text.dirty => self.ask(path, seen, cx),
            Check::Ours { .. } | Check::Other { .. } => self.accept(path, revision, check, cx),
            Check::Unread(stamp) => {
                self.unread.insert(path.clone(), stamp);
                match text.dirty {
                    true => self.ask(path, seen, cx),
                    false => _ = self.asked.remove(&path, cx),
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
        if let Answer::Fresh(check) = answer {
            self.accept(path, revision, check, cx);
        }
    }

    /// Прочитанного вместо текста никто не ждёт.
    fn forget_taking(&mut self, cx: &mut Cx<Self>) {
        for path in self.asked.ids() {
            if let Some(asked) = self.asked.get_mut(&path, cx) {
                asked.taking = None;
            }
        }
    }

    /// Запись снимка. Отметка на диске не та, что знает текст, - чужое не затирается, если там
    /// не прежняя своя запись.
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
            let ours = || matches!(compare(world, &file, before.as_slice()), Check::Ours { .. });
            if known.is_some() && world.stamp(&file) != known && !ours() {
                return Written::Refused;
            }

            world
                .write(&snapshot)
                .map_or_else(|it| Written::Failed(it.to_string()), Written::Done)
        });
        cx.query(query, move |answer| DiskMsg::Written {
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
        let failed = match answer {
            Answer::Fresh(Written::Done(stamp)) => {
                let path = path.clone();
                cx.to(TextsMsg::Saved {
                    path,
                    revision,
                    state,
                    stamp,
                });

                false
            }
            _ => true,
        };
        let ended = DiskMsg::Ended {
            path: path.clone(),
            revision,
        };
        if failed {
            cx.emit(DiskEvent::Written { path, failed });
            cx.to(ended);
        } else {
            cx.to(ended);
            cx.emit(DiskEvent::Written { path, failed });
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
    const WATCHES: &'static [Family] = &[Family::Project, Family::Text];
    type Msg = DiskMsg;
    type Event = DiskEvent;

    fn handle(&mut self, msg: DiskMsg, cx: &mut Cx<Self>) {
        match msg {
            DiskMsg::Seen(paths) => self.seen(paths, cx),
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
            DiskMsg::Ended { path, revision } => self.ended(path, revision, cx),
            DiskMsg::Taken {
                path,
                revision,
                answer,
            } => self.taken(path, revision, answer, cx),
        }
    }

    /// Сброшенный `Texts` мог не получить итог: полная сверка.
    fn on(&mut self, event: &Event, cx: &mut Cx<Self>) {
        let Event::Exec(ExecEvent::Failed(Part::Texts)) = event else {
            return;
        };
        self.sweep = Some(cx.now);
        self.forget_taking(cx);
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Project(()) => {
                let root = cx.see::<Project>(&());
                if self.watch.as_ref().map(|(root, _)| root) != root {
                    self.watch = root.map(|root| {
                        let sub = cx.subscribe(Watch(root.clone()), DiskMsg::Seen);

                        (root.clone(), sub)
                    });
                }
            }
            KeyRef::Text(path) => {
                let text = cx.see::<Text>(path);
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

    fn next_deadline(&self, _: Instant) -> Option<Due> {
        self.sweep.map(|at| Due {
            at,
            frames: false,
            why: SWEEP_DEADLINE,
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.sweep.take().is_some() {
            cx.emit(DiskEvent::Changed {
                paths: Vec::new(),
                all: true,
            });
            for path in cx.ids::<Text>() {
                self.check(path, cx);
            }
        }
    }

    /// Слежка, вопросы и свои записи остаются; перемены упавшей пачки потеряны - полная сверка.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Disk {
            watch: self.watch.take(),
            asked: std::mem::take(&mut self.asked),
            own: std::mem::take(&mut self.own),
            sweep: Some(cx.now),
            ..Disk::default()
        };
        self.forget_taking(cx);
    }
}
