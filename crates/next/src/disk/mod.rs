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
        work::{Answer, Feed, Lane, Query, Slot, Stream, Sub},
    },
    texts::{msg::TextsMsg, view::Text},
    world::{DiskStamp, World},
};
use msg::{Check, DiskEvent, DiskMsg, Written};
use view::Writing;

/// Сколько после записи файла его перемены считаются своими.
const OWN: Duration = Duration::from_secs(2);

/// Запись файла; просили ещё одну - после этой, поверх чужих перемен или нет.
struct Pending {
    again: Option<bool>,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    Changed,
    Gone,
}

/// Вопрос о файле.
struct Asked {
    what: What,
    /// Ревизия текста, вместо которого читается файл с диска.
    taking: Option<u64>,
}

#[derive(Default)]
pub struct Disk {
    watch: Option<(PathBuf, Sub)>,
    /// Вопросы о переменах, по одному на путь.
    asked: Tracked<Asked>,
    writing_now: Tracked<Pending>,
    /// Файлы, которые писал редактор, и когда.
    own: HashMap<PathBuf, Instant>,
    /// Отметки, с которыми файл прочесть не удалось.
    unread: HashMap<PathBuf, DiskStamp>,
    /// Полная сверка после сброса.
    sweep: Option<Instant>,
}

feeds! { Disk {
    writing_now: Pending[path: PathBuf] => { Writing(path) }
    asked: Asked[path: PathBuf] => { Standing((Part::Disk, path)) }
} }

impl View<Writing> for Pending {
    fn view(&self, _: &PathBuf, _: &mut Reader) {}
}

impl View<Standing> for Asked {
    fn view(&self, path: &PathBuf, _: &mut Reader) -> StandingView {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let (what, options) = match self.what {
            What::Changed => ("изменился на диске", ["Записать мой", "Взять с диска"]),
            What::Gone => ("удалён с диска", ["Сохранить снова", "Закрыть вкладку"]),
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

/// Сверка файла `path` с отметкой `known`; `read` - прочитать изменённый, если с этой отметкой
/// (`unread`) его ещё не пробовали.
fn check(
    world: &dyn World,
    path: &Path,
    known: Option<DiskStamp>,
    unread: Option<DiskStamp>,
    read: bool,
) -> Check {
    match world.stamp(path) {
        None => Check::Gone,
        Some(stamp) if Some(stamp) == known => Check::Same,
        Some(stamp) if !read => Check::Changed { stamp, text: None },
        Some(stamp) if Some(stamp) == unread => Check::Unread(stamp),
        Some(stamp) => match world.read(path) {
            Ok((text, read)) => Check::Changed {
                stamp: read.unwrap_or(stamp),
                text: Some(text),
            },
            Err(_) => Check::Unread(stamp),
        },
    }
}

/// Место сверки файла.
const CHECK: &str = "сверка с диском";

impl Disk {
    /// Сверяет открытый файл с диском; пишущийся сверит конец записи.
    fn check(&mut self, path: &PathBuf, cx: &mut Cx<Self>) {
        let Some(text) = cx.see::<Text>(path) else {
            return;
        };
        if self.writing_now.get(path).is_some() {
            return;
        }
        let (known, unread) = (text.disk, self.unread.get(path).copied());
        let (file, clean, revision) = (path.clone(), !text.dirty, text.revision());
        let query = Query::new(Lane::Reads, move |world| {
            check(world, &file, known, unread, clean)
        });
        let path = path.clone();
        cx.query(query.at(Slot::of(CHECK, &path)), move |answer| {
            let path = path.clone();

            DiskMsg::Checked {
                path,
                revision,
                answer,
            }
        });
    }

    /// Пути сменились: о чужих - событие; сверка открытых.
    fn seen(&mut self, paths: Vec<PathBuf>, cx: &mut Cx<Self>) {
        self.own.retain(|_, at| cx.now - *at < OWN);
        let foreign = paths.iter().filter(|path| !self.own.contains_key(*path));
        let foreign: Vec<PathBuf> = foreign.cloned().collect();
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
        let held = text.dirty || self.asked.get(&path).is_some();
        match check {
            Check::Same => _ = self.asked.remove(&path, cx),
            Check::Gone if text.disk.is_none() => {}
            Check::Gone => self.ask(path, What::Gone, cx),
            Check::Changed { stamp, .. } if Some(stamp) == text.disk => {}
            Check::Changed { .. } | Check::Unread(_) if held => {
                self.ask(path, What::Changed, cx);
            }
            Check::Changed {
                stamp,
                text: Some(buffer),
            } => {
                let current = text.revision() == revision;
                cx.to(TextsMsg::Reload {
                    path: path.clone(),
                    revision,
                    buffer,
                    stamp: Some(stamp),
                    force: false,
                });
                if !current {
                    self.check(&path, cx);
                }
            }
            // Текст не читался из-за правок, а их уже нет.
            Check::Changed { text: None, .. } => self.check(&path, cx),
            Check::Unread(stamp) => _ = self.unread.insert(path, stamp),
        }
    }

    fn ask(&mut self, path: PathBuf, what: What, cx: &mut Cx<Self>) {
        match self.asked.get_mut(&path, cx) {
            Some(asked) => asked.what = what,
            None => {
                let taking = None;
                self.asked.insert(path, Asked { what, taking }, cx);
            }
        }
    }

    /// Читает файл, чтобы заменить им правленый текст; вопрос стоит до ответа.
    fn take(&mut self, path: PathBuf, cx: &mut Cx<Self>) {
        let revision = cx.see::<Text>(&path).map(|text| text.revision());
        let (Some(asked), Some(revision)) = (self.asked.get_mut(&path, cx), revision) else {
            return;
        };
        asked.taking = Some(revision);
        let file = path.clone();
        let query = Query::new(Lane::Reads, move |world| {
            world.read(&file).map_err(|error| error.to_string())
        });
        cx.query(query, move |answer| {
            let path = path.clone();

            DiskMsg::Taken {
                path,
                revision,
                answer,
            }
        });
    }

    /// Запись снимка; файл уже пишется - нынешний текст ляжет после.
    fn write(&mut self, snapshot: pepe_core::Snapshot, state: u64, over: bool, cx: &mut Cx<Self>) {
        let (path, revision) = (snapshot.path().to_owned(), snapshot.revision());
        if let Some(Pending { again }) = self.writing_now.get_mut(&path, cx) {
            *again = Some(over || *again == Some(true));
            return;
        }
        self.own.insert(path.clone(), cx.now);
        self.writing_now
            .insert(path.clone(), Pending { again: None }, cx);
        let known = cx
            .see::<Text>(&path)
            .and_then(|text| text.disk)
            .filter(|_| !over);
        let file = path.clone();
        let query = Query::new(Lane::Writes, move |world| {
            if known.is_some() && world.stamp(&file) != known {
                return Written::Refused;
            }

            world
                .write(&snapshot)
                .map_or_else(|it| Written::Failed(it.to_string()), Written::Done)
        });
        cx.query(query.keep(), move |answer| DiskMsg::Written {
            path: path.clone(),
            revision,
            state,
            answer,
        });
    }

    /// Запись кончилась: отметка - тексту, затем сверка с тем, что сменилось за время записи.
    fn written(&mut self, path: PathBuf, saved: Option<TextsMsg>, cx: &mut Cx<Self>) {
        self.own.insert(path.clone(), cx.now);
        let again = self.writing_now.remove(&path, cx).and_then(|it| it.again);
        let failed = saved.is_none();
        if let Some(saved) = saved {
            cx.to(saved);
            if let Some(over) = again {
                let paths = vec![path.clone()];
                cx.to(TextsMsg::Save { paths, over });
            }
        }
        cx.emit(DiskEvent::Written { failed });
        cx.to(DiskMsg::Check(path));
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
            DiskMsg::Check(path) => self.check(&path, cx),
            DiskMsg::Checked {
                path,
                revision,
                answer: Answer::Fresh(check),
            } => self.checked(path, revision, check, cx),
            DiskMsg::Checked { .. } => {}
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
            } => {
                let saved = match answer {
                    Answer::Fresh(Written::Done(stamp)) => Some(TextsMsg::Saved {
                        path: path.clone(),
                        revision,
                        state,
                        stamp,
                    }),
                    _ => None,
                };
                self.written(path, saved, cx);
            }
            DiskMsg::Taken {
                path,
                revision,
                answer: Answer::Fresh(Ok((buffer, stamp))),
            } => {
                let asked = self.asked.get(&path);
                if asked.is_some_and(|asked| asked.taking == Some(revision)) {
                    self.asked.remove(&path, cx);
                }
                cx.to(TextsMsg::Reload {
                    path,
                    revision,
                    buffer,
                    stamp,
                    force: true,
                });
            }
            DiskMsg::Taken { .. } => {}
        }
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
            KeyRef::Text(path) if cx.see::<Text>(path).is_none() => {
                self.unread.remove(path);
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
        let Some(what) = self.asked.get(&path).map(|asked| asked.what) else {
            return;
        };
        match (what, choice) {
            (_, 0) => {
                self.asked.remove(&path, cx);
                cx.to(TextsMsg::Save {
                    paths: vec![path],
                    over: true,
                });
            }
            (What::Changed, _) => self.take(path, cx),
            (What::Gone, _) => cx.to(TextsMsg::Drop { paths: vec![path] }),
        }
    }

    fn next_deadline(&self, _: Instant) -> Option<Due> {
        self.sweep.map(|at| Due {
            at,
            frames: false,
            why: "полная сверка",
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

    /// Слежка, вопросы и чьи записи свои остаются; перемены упавшей пачки потеряны - полная
    /// сверка.
    fn reset_after_panic(&mut self, cx: &mut Cx<Self>) {
        *self = Disk {
            watch: self.watch.take(),
            asked: std::mem::take(&mut self.asked),
            own: std::mem::take(&mut self.own),
            sweep: Some(cx.now),
            ..Disk::default()
        };
    }
}
