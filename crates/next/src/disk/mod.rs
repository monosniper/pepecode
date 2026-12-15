//! Файлы открытых текстов на диске: отметки, чужие перемены, запись, вопросы о перемене.

pub mod msg;
pub mod view;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use crate::{
    exec::{
        Component, Cx, Due, Family, KeyRef, Part, Reader, Tracked, View, feeds,
        input::Input,
        view::{AreaId, Project, Standing, StandingView},
        work::{Answer, Feed, Lane, Query, Stream, Sub},
    },
    panes::msg::PanesMsg,
    texts::{msg::TextsMsg, view::Text},
    world::{DiskStamp, World},
};
use msg::{Check, DiskEvent, DiskMsg, Written};
use view::{Changes, Stamp};

/// Сколько после начала записи файла его перемены считаются своими.
const OWN: Duration = Duration::from_secs(2);

struct Known(Option<DiskStamp>);

/// Чужие перемены под корнем.
struct Foreign(u64);

#[derive(Clone, Copy, PartialEq)]
enum Asked {
    Changed,
    Gone,
}

#[derive(Default)]
pub struct Disk {
    watch: Option<Sub>,
    stamps: Tracked<Known>,
    roots: Tracked<Foreign>,
    /// Вопросы о переменах, по одному на путь.
    asked: Tracked<Asked>,
    /// Файлы, которые пишет редактор, и когда запись началась.
    writing: HashMap<PathBuf, Instant>,
    /// Полная сверка после сброса.
    sweep: Option<Instant>,
}

feeds! { Disk {
    stamps: Known[path: PathBuf] => { Stamp(path) }
    roots: Foreign[path: PathBuf] => { Changes(path) }
    asked: Asked[path: PathBuf] => { Standing((Part::Disk, path)) }
} }

impl View<Stamp> for Known {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> Option<DiskStamp> {
        self.0
    }
}

impl View<Changes> for Foreign {
    fn view(&self, _: &PathBuf, _: &mut Reader) -> u64 {
        self.0
    }
}

impl View<Standing> for Asked {
    fn view(&self, path: &PathBuf, _: &mut Reader) -> StandingView {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let (what, options) = match self {
            Asked::Changed => ("изменился на диске", ["Записать мой", "Взять с диска"]),
            Asked::Gone => ("удалён с диска", ["Сохранить снова", "Закрыть вкладку"]),
        };

        StandingView {
            title: format!("{name} {what}"),
            options: options.map(String::from).into(),
            primary: 1,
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

/// Сверка файла `path` с отметкой `known`; `read` - прочитать изменённый.
fn check(world: &dyn World, path: &Path, known: Option<DiskStamp>, read: bool) -> Check {
    match world.stamp(path) {
        None => Check::Gone,
        Some(stamp) if Some(stamp) == known => Check::Same,
        Some(stamp) => {
            let text = read.then(|| world.read(path).ok()).flatten();
            let (text, read) = text.map_or((None, None), |(text, stamp)| (Some(text), stamp));

            Check::Changed {
                stamp: read.unwrap_or(stamp),
                text,
            }
        }
    }
}

impl Disk {
    fn set_stamp(&mut self, path: PathBuf, stamp: Option<DiskStamp>, cx: &mut Cx<Self>) {
        match self.stamps.get_mut(&path, cx) {
            Some(known) => known.0 = stamp,
            None => _ = self.stamps.insert(path, Known(stamp), cx),
        }
    }

    fn check(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(&path) else {
            return;
        };
        let known = self.stamps.get(&path).and_then(|known| known.0);
        let (file, clean) = (path.clone(), !text.dirty);
        let query = Query::new(Lane::Reads, move |world| check(world, &file, known, clean));
        cx.query(query, move |answer| DiskMsg::Checked(path.clone(), answer));
    }

    fn check_all(&mut self, cx: &mut Cx<Self>) {
        for path in cx.ids::<Text>() {
            self.check(path.clone(), cx);
        }
    }

    /// Чужие перемены: счётчик корня; сверка открытых.
    fn seen(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        self.writing.retain(|_, at| cx.now - *at < OWN);
        let foreign = |path: &PathBuf| !self.writing.contains_key(path);
        if paths.iter().any(foreign) {
            self.count(cx);
        }
        for path in paths {
            self.check(path, cx);
        }
    }

    fn count(&mut self, cx: &mut Cx<Self>) {
        if let Some(root) = cx.see::<Project>(&())
            && let Some(foreign) = self.roots.get_mut(root, cx)
        {
            foreign.0 += 1;
        }
    }

    fn checked(&mut self, path: PathBuf, check: Check, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(&path) else {
            return;
        };
        match check {
            Check::Same => {}
            Check::Gone => _ = self.asked.insert(path, Asked::Gone, cx),
            Check::Changed { .. } if text.dirty => {
                self.asked.insert(path, Asked::Changed, cx);
            }
            Check::Changed {
                stamp,
                text: Some(buffer),
            } => {
                self.set_stamp(path, Some(stamp), cx);
                cx.to(TextsMsg::Reload(buffer));
            }
            // Текст не читался из-за правок, а их уже нет.
            Check::Changed { text: None, .. } => self.check(path, cx),
        }
    }

    /// Запись снимка.
    fn write(&mut self, snapshot: pepe_core::Snapshot, state: u64, cx: &mut Cx<Self>) {
        let path = snapshot.path().to_owned();
        self.writing.insert(path.clone(), cx.now);
        let known = self.stamps.get(&path).and_then(|known| known.0);
        let file = path.clone();
        let query = Query::new(Lane::Writes, move |world| {
            // Без отметки запись идёт поверх.
            if known.is_some() && world.stamp(&file) != known {
                return Written::Refused;
            }

            world
                .write(&snapshot)
                .map_or_else(|it| Written::Failed(it.to_string()), Written::Done)
        });
        cx.query(query, move |answer| DiskMsg::Written {
            path: path.clone(),
            state,
            answer,
        });
    }
}

impl Component for Disk {
    const PART: Part = Part::Disk;
    const WATCHES: &'static [Family] = &[Family::Project, Family::Text];
    type Msg = DiskMsg;
    type Event = DiskEvent;

    fn handle(&mut self, msg: DiskMsg, cx: &mut Cx<Self>) {
        match msg {
            DiskMsg::Stamped { path, stamp } => self.set_stamp(path, stamp, cx),
            DiskMsg::Seen(paths) => self.seen(paths, cx),
            DiskMsg::Checked(path, Answer::Fresh(check)) => self.checked(path, check, cx),
            DiskMsg::Checked(..) => {}
            DiskMsg::Write { snapshot, state } => self.write(snapshot, state, cx),
            DiskMsg::Written {
                path,
                state,
                answer: Answer::Fresh(Written::Done(stamp)),
            } => {
                self.set_stamp(path.clone(), stamp, cx);
                cx.to(TextsMsg::Saved { path, state });
                cx.emit(DiskEvent::Written { failed: false });
            }
            DiskMsg::Written { path, answer, .. } => {
                if matches!(answer, Answer::Fresh(Written::Refused)) {
                    self.asked.insert(path, Asked::Changed, cx);
                }
                cx.emit(DiskEvent::Written { failed: true });
            }
            DiskMsg::Taken(path, Answer::Fresh(Ok((buffer, stamp)))) => {
                self.asked.remove(&path, cx);
                self.set_stamp(path, stamp, cx);
                cx.to(TextsMsg::Reload(buffer));
            }
            DiskMsg::Taken(..) => {}
        }
    }

    fn changed(&mut self, key: &KeyRef, cx: &mut Cx<Self>) {
        match key {
            KeyRef::Project(()) => {
                if let Some(root) = cx.see::<Project>(&()).filter(|_| self.watch.is_none()) {
                    self.watch = Some(cx.subscribe(Watch(root.clone()), DiskMsg::Seen));
                    self.roots.insert(root.clone(), Foreign(0), cx);
                }
            }
            KeyRef::Text(path) if cx.see::<Text>(path).is_none() => {
                self.stamps.remove(path, cx);
                self.asked.remove(path, cx);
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
        let Some(&asked) = self.asked.get(&path) else {
            return;
        };
        match (asked, choice) {
            (_, 0) => {
                self.asked.remove(&path, cx);
                self.set_stamp(path.clone(), None, cx);
                cx.to(TextsMsg::Save(vec![path]));
            }
            (Asked::Changed, _) => {
                let file = path.clone();
                let query = Query::new(Lane::Reads, move |world| {
                    world.read(&file).map_err(|error| error.to_string())
                });
                cx.query(query, move |answer| DiskMsg::Taken(path.clone(), answer));
            }
            (Asked::Gone, _) => cx.to(PanesMsg::Close(path)),
        }
    }

    fn next_deadline(&self) -> Option<Due> {
        self.sweep.map(|at| Due {
            at,
            frames: false,
            why: "полная сверка",
        })
    }

    fn deadline(&mut self, cx: &mut Cx<Self>) {
        if self.sweep.take().is_some() {
            self.count(cx);
            self.check_all(cx);
        }
    }

    /// Слежка, отметки и вопросы остаются; перемены упавшей пачки потеряны - полная сверка.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        self.sweep = Some(cx.now);
    }
}
