//! Работа: полосы, запросы, подписки, кэш ответов.

use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Weak, mpsc::Sender},
};

use super::{
    Msg, Part,
    key::{KeyRef, Seen, Stored},
};
use crate::world::{DiskStamp, World};

/// Очередь работ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lane {
    /// Чтение файлов.
    Reads,
    /// Запись файлов: по порядку.
    Writes,
    /// Уведомления и вопросы процесса сервера языка: по порядку.
    Server(SubId),
}

impl Lane {
    /// Сколько работ полосы идёт сразу.
    fn limit(self) -> usize {
        match self {
            Lane::Reads => 4,
            Lane::Writes | Lane::Server(_) => 1,
        }
    }
}

/// Ответ на запрос.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer<V> {
    /// Сохранённый ответ; свежий, если он другой, - следом.
    Cached(V),
    Fresh(V),
    /// Поток упал или полосы нет.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot(pub(super) u64);

type Job<V> = Box<dyn FnOnce(&dyn World) -> V + Send>;

pub struct Query<V> {
    pub lane: Lane,
    /// Место: повторный запрос хозяина с тем же местом отменяет прежний.
    pub place: Option<&'static str>,
    pub run: Job<V>,
}

impl<V> Query<V> {
    pub fn new(lane: Lane, run: impl FnOnce(&dyn World) -> V + Send + 'static) -> Self {
        Query {
            lane,
            place: None,
            run: Box::new(run),
        }
    }

    pub fn at(self, place: &'static str) -> Self {
        Query {
            place: Some(place),
            ..self
        }
    }
}

/// Факт, от которого зависит ответ: версия экземпляра либо поле вида, которое называет
/// содержимое.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fact {
    Version(KeyRef, u64),
    Revision(PathBuf, u64),
    OnDisk(PathBuf, DiskStamp),
}

impl Fact {
    /// Версия экземпляра; `None` - он не опубликован.
    pub fn version<K: Stored>(seen: &Seen, id: &K::Id) -> Option<Fact> {
        Some(Fact::Version(K::key(id), seen.version::<K>(id)?))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CacheKey {
    pub question: String,
    pub facts: Vec<Fact>,
}

/// Сколько ответов помнит полоса.
const LIMIT: usize = 256;

/// Ответы полосы; лишние вытесняются по давности.
pub struct Cache<V> {
    entries: BTreeMap<CacheKey, (V, u64)>,
    tick: u64,
}

impl<V> Default for Cache<V> {
    fn default() -> Self {
        Cache {
            entries: BTreeMap::new(),
            tick: 0,
        }
    }
}

impl<V: Clone> Cache<V> {
    fn get(&mut self, key: &CacheKey) -> Option<V> {
        self.tick += 1;
        let (value, used) = self.entries.get_mut(key)?;
        *used = self.tick;

        Some(value.clone())
    }

    fn put(&mut self, key: CacheKey, value: V) {
        self.tick += 1;
        self.entries.insert(key, (value, self.tick));
        if self.entries.len() > LIMIT {
            let oldest = self.entries.iter().min_by_key(|(_, (_, used))| *used);
            if let Some(key) = oldest.map(|(key, _)| key.clone()) {
                self.entries.remove(&key);
            }
        }
    }
}

/// Кэши полос по типу ответа.
#[derive(Default)]
pub struct Caches {
    server: BTreeMap<SubId, Cache<crate::servers::view::ServerReply>>,
}

/// Ответ, который кэширует полоса.
pub trait Cached: Clone + PartialEq + Send + 'static {
    /// Кэш полосы `lane`; `None` - эта полоса таких ответов не помнит.
    fn cache(caches: &mut Caches, lane: Lane) -> Option<&mut Cache<Self>>;
}

impl Cached for crate::servers::view::ServerReply {
    fn cache(caches: &mut Caches, lane: Lane) -> Option<&mut Cache<Self>> {
        match lane {
            Lane::Server(server) => Some(caches.server.entry(server).or_default()),
            _ => None,
        }
    }
}

type ReplyTo<V> = Arc<dyn Fn(Answer<V>) -> Msg + Send + Sync>;
/// Итог работы на потоке исполнителя: сообщение хозяину.
type Finish = Box<dyn FnOnce(&mut Caches) -> Option<Msg> + Send>;
type Run = Job<Finish>;
/// Отказ хозяину.
type Lost = Box<dyn FnOnce() -> Option<Msg> + Send>;
/// Сохранённый ответ и работа.
type Begin = Box<dyn FnOnce(&mut Caches) -> (Option<Msg>, Run)>;

/// Запрос до постановки в полосу.
pub struct Start {
    lane: Lane,
    place: Option<&'static str>,
    begin: Begin,
    lost: Lost,
}

impl Start {
    pub(super) fn plain<V: Send + 'static>(query: Query<V>, reply: ReplyTo<V>) -> Self {
        let Query { lane, place, run } = query;
        let lost = reply.clone();
        let work: Run = Box::new(move |world| {
            let value = run(world);

            Box::new(move |_| Some(reply(Answer::Fresh(value))))
        });

        Start {
            lane,
            place,
            begin: Box::new(move |_| (None, work)),
            lost: Box::new(move || Some(lost(Answer::Failed))),
        }
    }

    pub(super) fn cached<V: Cached>(query: Query<V>, key: CacheKey, reply: ReplyTo<V>) -> Self {
        let Query { lane, place, run } = query;
        let lost = reply.clone();
        let begin = move |caches: &mut Caches| {
            let known = V::cache(caches, lane).and_then(|cache| cache.get(&key));
            let first = known.clone().map(|value| reply(Answer::Cached(value)));
            let work: Run = Box::new(move |world| {
                let fresh = run(world);

                Box::new(move |caches| {
                    if let Some(cache) = V::cache(caches, lane) {
                        cache.put(key, fresh.clone());
                    }

                    (known.as_ref() != Some(&fresh)).then(|| reply(Answer::Fresh(fresh)))
                })
            });

            (first, work)
        };

        Start {
            lane,
            place,
            begin: Box::new(begin),
            lost: Box::new(move || Some(lost(Answer::Failed))),
        }
    }

    pub(super) fn tell(lane: Lane, run: impl FnOnce(&dyn World) + Send + 'static) -> Self {
        let work: Run = Box::new(move |world| {
            run(world);

            Box::new(|_| None)
        });

        Start {
            lane,
            place: None,
            begin: Box::new(move |_| (None, work)),
            lost: Box::new(|| None),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SubId(u64);

/// Источник подписки.
pub trait Stream: Send + 'static {
    type Item: Send + 'static;

    fn open(self, world: &dyn World, feed: Feed<Self::Item>);
}

/// Конец подписки у `World`: каждое значение уходит хозяину сообщением.
pub struct Feed<T> {
    id: SubId,
    send: Arc<dyn Fn(T) + Send + Sync>,
}

impl<T> Clone for Feed<T> {
    fn clone(&self) -> Self {
        Feed {
            id: self.id,
            send: self.send.clone(),
        }
    }
}

impl<T> Feed<T> {
    pub fn id(&self) -> SubId {
        self.id
    }

    pub fn send(&self, item: T) {
        (self.send)(item);
    }
}

/// Значение подписки `SubId`: сообщение хозяину.
pub(super) type Arrival = (SubId, Msg);

/// Подписка: живёт, пока живо значение.
#[derive(Debug)]
pub struct Sub {
    id: SubId,
    _alive: Arc<()>,
}

type Open = Box<dyn FnOnce(&dyn World, Sender<Arrival>)>;

pub(super) struct Opening {
    id: SubId,
    alive: Weak<()>,
    open: Open,
}

impl Sub {
    pub fn id(&self) -> SubId {
        self.id
    }

    pub(super) fn open<S: Stream>(
        number: u64,
        stream: S,
        item: impl Fn(S::Item) -> Msg + Send + Sync + 'static,
    ) -> (Sub, Opening) {
        let (id, alive) = (SubId(number), Arc::new(()));
        let weak = Arc::downgrade(&alive);
        let open = move |world: &dyn World, sender: Sender<Arrival>| {
            let send = Arc::new(move |it| {
                // Исполнителя нет: слушать некому.
                let _ = sender.send((id, item(it)));
            });
            stream.open(world, Feed { id, send });
        };

        (
            Sub { id, _alive: alive },
            Opening {
                id,
                alive: weak,
                open: Box::new(open),
            },
        )
    }
}

pub(super) enum WorkOp {
    Start { id: u64, owner: Part, start: Start },
    Cancel { owner: Part, place: &'static str },
    Open { owner: Part, open: Opening },
}

struct Work {
    owner: Part,
    lane: Lane,
    place: Option<&'static str>,
    lost: Lost,
}

struct Queue {
    waiting: VecDeque<(u64, Run)>,
    running: usize,
}

/// Работа, взятая из полосы.
pub struct Taken {
    id: u64,
    lane: Lane,
    run: Run,
}

/// Итог взятой работы; `None` - она упала.
pub struct Finished {
    id: u64,
    lane: Lane,
    finish: Option<Finish>,
}

impl Taken {
    pub fn lane(&self) -> Lane {
        self.lane
    }

    /// Исполняет работу; на любом потоке.
    pub fn run(self, world: &dyn World) -> Finished {
        let (id, lane, run) = (self.id, self.lane, self.run);
        let run = std::panic::AssertUnwindSafe(|| run(world));
        let finish = std::panic::catch_unwind(run).ok();

        Finished { id, lane, finish }
    }
}

/// Учёт работ по хозяину.
pub(super) struct Works {
    table: BTreeMap<u64, Work>,
    lanes: BTreeMap<Lane, Queue>,
    subs: BTreeMap<SubId, (Part, Weak<()>)>,
    caches: Caches,
    arrivals: Sender<Arrival>,
}

impl Works {
    pub(super) fn new(arrivals: Sender<Arrival>) -> Self {
        Works {
            table: BTreeMap::new(),
            lanes: BTreeMap::new(),
            subs: BTreeMap::new(),
            caches: Caches::default(),
            arrivals,
        }
    }

    /// Ставит работу; ответ, который готов сразу.
    pub(super) fn apply(&mut self, op: WorkOp, world: &dyn World) -> Option<Msg> {
        match op {
            WorkOp::Cancel { owner, place } => {
                self.drop_works(|work| work.owner == owner && work.place == Some(place));

                None
            }
            WorkOp::Open { owner, open } => {
                self.subs.insert(open.id, (owner, open.alive));
                (open.open)(world, self.arrivals.clone());

                None
            }
            WorkOp::Start { id, owner, start } => {
                let Start {
                    lane,
                    place,
                    begin,
                    lost,
                } = start;
                if place.is_some() {
                    self.drop_works(|work| work.owner == owner && work.place == place);
                }
                if matches!(lane, Lane::Server(server) if !self.subs.contains_key(&server)) {
                    return lost();
                }
                let (first, run) = begin(&mut self.caches);
                self.table.insert(
                    id,
                    Work {
                        owner,
                        lane,
                        place,
                        lost,
                    },
                );
                let queue = self.lanes.entry(lane).or_insert_with(|| Queue {
                    waiting: VecDeque::new(),
                    running: 0,
                });
                queue.waiting.push_back((id, run));

                first
            }
        }
    }

    fn drop_works(&mut self, dropped: impl Fn(&Work) -> bool) {
        self.table.retain(|_, work| !dropped(work));
        let table = &self.table;
        for queue in self.lanes.values_mut() {
            queue.waiting.retain(|(id, _)| table.contains_key(id));
        }
    }

    /// Хозяин сброшен: его работ нет.
    pub(super) fn forget(&mut self, owner: Part) {
        self.drop_works(|work| work.owner == owner);
    }

    /// Кончает подписки, чьё значение хозяин уронил; отказы запросам в их полосы.
    pub(super) fn end_dropped(&mut self, world: &dyn World) -> Vec<Msg> {
        let dead = |(_, alive): &(Part, Weak<()>)| alive.strong_count() == 0;
        let ended: Vec<SubId> = self
            .subs
            .iter()
            .filter(|(_, sub)| dead(sub))
            .map(|(id, _)| *id)
            .collect();
        let mut lost = Vec::new();
        for id in ended {
            self.subs.remove(&id);
            self.lanes.remove(&Lane::Server(id));
            self.caches.server.remove(&id);
            world.stop(id);
            let gone = self
                .table
                .extract_if(.., |_, work| work.lane == Lane::Server(id));
            lost.extend(gone.filter_map(|(_, work)| (work.lost)()));
        }

        lost
    }

    /// Жива ли подписка: значение, посланное до её конца, не доставляется.
    pub(super) fn subscribed(&self, id: SubId) -> bool {
        self.subs.contains_key(&id)
    }

    /// Следующие работы полос в пределах их параллельности.
    pub(super) fn take(&mut self) -> Vec<Taken> {
        let mut taken = Vec::new();
        for (&lane, queue) in &mut self.lanes {
            while queue.running < lane.limit()
                && let Some((id, run)) = queue.waiting.pop_front()
            {
                queue.running += 1;
                taken.push(Taken { id, lane, run });
            }
        }

        taken
    }

    /// Итог работы: сообщение хозяину; отменённой - ничего.
    pub(super) fn finished(&mut self, done: Finished) -> Option<Msg> {
        if let Some(queue) = self.lanes.get_mut(&done.lane) {
            queue.running -= 1;
        }
        let work = self.table.remove(&done.id)?;
        match done.finish {
            Some(finish) => finish(&mut self.caches),
            None => (work.lost)(),
        }
    }
}
