//! Работа: полосы, запросы, вопросы, подписки, кэш ответов.

use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Weak, mpsc::Sender},
    time::Instant,
};

use super::{
    Msg, Part,
    ask::AskId,
    component::{Step, withdrawn},
};
pub use crate::list::Sign;
use crate::world::{FileColors, GitSaid, Grepped, Pasted, ServerReply, World};

/// Очередь работ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lane {
    /// Чтение файлов.
    Reads,
    /// Запись файлов: по порядку.
    Writes,
    /// Разбор текстов.
    Highlight,
    /// Поиск и установка программ, просьбы системе.
    Tools,
    /// Обход файлов проекта и поиск в них и в тексте.
    Search,
    /// Создание, перенос, корзина: копия большой папки длится минутами и записи не держит.
    Files,
    /// Чтение буфера обмена: по порядку.
    Clipboard,
    /// Отправка уведомлений и вопросов процессу сервера языка: по порядку.
    Server(Process),
    /// Команды git проекта.
    Git,
    /// Рисование страниц PDF: свежие просьбы первыми, чтения файлов не ждут.
    Pages,
}

/// Процесс полосы; строит только `Sub`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Process(SubId);

impl Lane {
    /// Сколько работ полосы идёт сразу.
    fn limit(self) -> usize {
        match self {
            Lane::Reads | Lane::Highlight => 4,
            Lane::Pages => 2,
            // Установка длится минутами и остальных не держит, снятые поиски бросаются с полпути.
            // Ветки с сервера читаются минутами и авторов строк не держат.
            Lane::Tools | Lane::Files | Lane::Search | Lane::Git => 16,
            Lane::Writes | Lane::Clipboard | Lane::Server(_) => 1,
        }
    }

    /// Новое идёт первым, а повторный запрос вытесняет только стоящий в очереди: начатому дают
    /// кончиться, и его ответ доходит. Два запроса одного места сразу не идут.
    fn newest_first(self) -> bool {
        matches!(self, Lane::Highlight | Lane::Pages)
    }
}

/// Ответ на запрос.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer<V> {
    /// Сохранённый ответ; свежий, если он другой, - следом.
    Cached(V),
    Fresh(V),
    /// Поток упал, полосы нет или отвечающий отказал.
    Failed,
}

/// Место запроса: повторный запрос или вопрос хозяина с тем же местом отменяет прежний.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub name: &'static str,
    pub path: Option<PathBuf>,
    /// Номер места у файла: страница.
    pub index: usize,
}

impl Slot {
    pub const fn new(name: &'static str) -> Self {
        Slot {
            name,
            path: None,
            index: 0,
        }
    }

    pub fn of(name: &'static str, path: &Path) -> Self {
        Self::at(name, path, 0)
    }

    /// Место номер `index` у файла `path`.
    pub fn at(name: &'static str, path: &Path, index: usize) -> Self {
        Slot {
            name,
            path: Some(path.to_owned()),
            index,
        }
    }
}

/// Номер запроса у исполнителя и у `World`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RequestId(pub(super) u64);

/// Место для ответа процесса на отправленный вопрос.
pub struct Later<V> {
    id: RequestId,
    send: Box<dyn FnOnce(V) + Send>,
}

impl<V> Later<V> {
    pub fn id(&self) -> RequestId {
        self.id
    }

    pub fn send(self, value: V) {
        (self.send)(value);
    }

    /// То же место для ответа, который читает `read`: там, где ответ пришёл.
    pub fn reading<U>(self, read: impl FnOnce(U) -> V + Send + 'static) -> Later<U>
    where
        V: 'static,
    {
        let send = self.send;

        Later {
            id: self.id,
            send: Box::new(move |value| send(read(value))),
        }
    }
}

type Work<T> = Box<dyn FnOnce(&dyn World) -> T + Send>;

type Renewal<V> = Box<dyn FnOnce(&dyn World, Option<V>) -> V + Send>;

/// Ожидание ответа на поданную просьбу.
type Wait<V> = Box<dyn FnOnce() -> V + Send>;
type Ahead<V> = Box<dyn FnOnce(&dyn World) -> Wait<V>>;
type Asking<V> = Box<dyn FnOnce(&dyn World, Later<V>) + Send>;
type Stepping<V> = Box<dyn FnOnce(&dyn World, &dyn Fn(usize)) -> V + Send>;

enum Job<V> {
    /// Ответ - итог работы.
    Here(Work<V>),
    /// То же, но работа видит сохранённый ответ.
    Again(Renewal<V>),
    /// Просьба уходит миру, когда работа встаёт в полосу, поток ждёт ответа.
    Ahead(Ahead<V>),
    /// Работа - отправка, ответ придёт позже.
    Sent(Asking<V>),
    /// Ответ - итог работы, номера шагов по ходу приходят хозяину раньше него.
    Stepped(Stepping<V>),
}

/// Сохранённый ответ - спросившему и работе - и запоминание свежего.
type Recall<V> = Box<dyn FnOnce(&mut Caches, Lane) -> ([Option<V>; 2], Remember<V>)>;
/// Свежий ответ запомнен; `None` - он совпал с показанным сохранённым.
type Remember<V> = Box<dyn FnOnce(&mut Caches, V) -> Option<V> + Send>;

/// Нужен ли ещё ответ: запрос снят или заменён - работа бросается на полпути.
pub struct Wanted(Weak<()>);

impl Wanted {
    pub fn still(&self) -> bool {
        self.0.strong_count() > 0
    }
}

pub struct Query<V> {
    lane: Lane,
    /// Живо, пока запрос в таблице работ: по нему работа узнаёт, что её сняли.
    alive: Arc<()>,
    slot: Option<Slot>,
    keep: bool,
    sign: Option<Sign>,
    job: Job<V>,
    recall: Option<Recall<V>>,
}

impl<V> Query<V> {
    pub fn new(lane: Lane, run: impl FnOnce(&dyn World) -> V + Send + 'static) -> Self {
        Self::with(lane, Job::Here(Box::new(run)))
    }

    /// Долгая работа, которая бросается, когда её ответ больше не нужен.
    pub fn droppable(
        lane: Lane,
        run: impl FnOnce(&dyn World, &Wanted) -> V + Send + 'static,
    ) -> Self {
        let alive = Arc::new(());
        let wanted = Wanted(Arc::downgrade(&alive));
        let job = Job::Here(Box::new(move |world: &dyn World| run(world, &wanted)));

        Query {
            alive,
            ..Self::with(lane, job)
        }
    }

    /// Работа с ходом: номер каждого начатого шага она отдаёт в `step`, номера приходят хозяину
    /// сообщениями до ответа (`Cx::query_stepped`); у снятой работы - не приходят.
    pub fn stepped(
        lane: Lane,
        run: impl FnOnce(&dyn World, &dyn Fn(usize)) -> V + Send + 'static,
    ) -> Self {
        Self::with(lane, Job::Stepped(Box::new(run)))
    }

    /// Вопрос процессу подписки `sub`.
    pub fn to(sub: &Sub, send: impl FnOnce(&dyn World, Later<V>) + Send + 'static) -> Self {
        Self::with(sub.lane(), Job::Sent(Box::new(send)))
    }

    /// Вопрос `question` о `about`, ответ на который помнит полоса `lane`; годится ли
    /// сохранённый, решает работа: она отдаёт его же или новый.
    pub fn again(
        lane: Lane,
        (about, question): (About, String),
        run: impl FnOnce(&dyn World, Option<V>) -> V + Send + 'static,
    ) -> Self
    where
        V: Cached,
    {
        Self::with(lane, Job::Again(Box::new(run))).about(about, question)
    }

    fn with(lane: Lane, job: Job<V>) -> Self {
        Query {
            lane,
            alive: Arc::new(()),
            slot: None,
            keep: lane == Lane::Writes,
            sign: None,
            job,
            recall: None,
        }
    }

    pub fn at(self, slot: Slot) -> Self {
        Query {
            slot: Some(slot),
            ..self
        }
    }

    /// Работа меняет мир: ни отмена, ни повтор на её месте, ни сброс хозяина её не снимают, итог
    /// приходит, окно ждёт её конца. У полосы записи - всегда.
    pub fn keep(self) -> Self {
        Query { keep: true, ..self }
    }

    /// Пока работа не кончена и не отменена, горит знак `sign`.
    pub fn sign(self, sign: Sign) -> Self {
        Query {
            sign: Some(sign),
            ..self
        }
    }

    /// Ответ на `question` о `about` помнит полоса.
    pub fn about(self, about: About, question: String) -> Self
    where
        V: Cached,
    {
        let recall: Recall<V> = Box::new(move |caches, lane| {
            let Some(memory) = V::memory(caches, lane) else {
                return ([None, None], Box::new(|_, fresh| Some(fresh)));
            };
            let version = memory.version(&about);
            let key = (question, about, version);
            let known = memory.cache.get(&key);
            let shown = known.clone();
            let remember = move |caches: &mut Caches, fresh: V| {
                if !fresh.lasts() {
                    return shown.is_none().then_some(fresh);
                }
                if let Some(memory) = V::memory(caches, lane) {
                    memory.cache.put(key, fresh.clone(), V::LIMIT);
                }

                (shown.as_ref() != Some(&fresh)).then_some(fresh)
            };

            ([known.clone(), known], Box::new(remember))
        });

        Query {
            recall: Some(recall),
            ..self
        }
    }
}

impl Query<Pasted> {
    /// Чтение буфера обмена.
    pub fn paste() -> Self {
        Self::with(Lane::Clipboard, Job::Ahead(Box::new(|world| world.paste())))
    }
}

/// Что уведомление сменило для отвечающего.
#[derive(Clone, Debug, PartialEq)]
pub enum Touch {
    Nothing,
    File(PathBuf),
    All,
}

/// От чего зависит ответ.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum About {
    File(PathBuf),
    Project,
}

type Version = (u64, u64);
type CacheKey = (String, About, Version);

/// Сколько ответов помнит полоса, если их вид не говорит иного.
const LIMIT: usize = 256;

/// Ответы полосы; лишние вытесняются по давности.
struct Cache<V> {
    entries: BTreeMap<CacheKey, (V, u64)>,
    tick: u64,
}

impl<V: Clone> Cache<V> {
    fn get(&mut self, key: &CacheKey) -> Option<V> {
        self.tick += 1;
        let (value, used) = self.entries.get_mut(key)?;
        *used = self.tick;

        Some(value.clone())
    }

    fn put(&mut self, key: CacheKey, value: V, limit: usize) {
        self.tick += 1;
        self.entries.insert(key, (value, self.tick));
        if self.entries.len() > limit {
            let oldest = self.entries.iter().min_by_key(|(_, (_, used))| *used);
            if let Some(key) = oldest.map(|(key, _)| key.clone()) {
                self.entries.remove(&key);
            }
        }
    }
}

/// Память полосы: ответы и версии того, что отвечающему отправлено.
pub struct Memory<V> {
    cache: Cache<V>,
    all: u64,
    project: u64,
    files: BTreeMap<PathBuf, u64>,
}

impl<V> Default for Memory<V> {
    fn default() -> Self {
        Memory {
            cache: Cache {
                entries: BTreeMap::new(),
                tick: 0,
            },
            all: 0,
            project: 0,
            files: BTreeMap::new(),
        }
    }
}

impl<V> Memory<V> {
    fn version(&self, about: &About) -> Version {
        match about {
            About::File(path) => (self.all, self.files.get(path).copied().unwrap_or(0)),
            About::Project => (self.all, self.project),
        }
    }

    fn touch(&mut self, touch: Touch) {
        match touch {
            Touch::Nothing => {}
            Touch::File(path) => {
                *self.files.entry(path).or_default() += 1;
                self.project += 1;
            }
            Touch::All => self.all += 1,
        }
    }
}

/// Память полос по типу ответа; у процесса - пока жива его подписка.
#[derive(Default)]
pub struct Caches {
    server: BTreeMap<SubId, Memory<ServerReply>>,
    colors: Memory<FileColors>,
    found: Memory<Grepped>,
    git: Memory<GitSaid>,
}

impl Caches {
    fn touch(&mut self, lane: Lane, touch: Touch) {
        match lane {
            Lane::Server(Process(server)) => self.server.entry(server).or_default().touch(touch),
            Lane::Highlight => self.colors.touch(touch),
            Lane::Search => self.found.touch(touch),
            Lane::Git => self.git.touch(touch),
            Lane::Reads
            | Lane::Writes
            | Lane::Files
            | Lane::Tools
            | Lane::Clipboard
            | Lane::Pages => {}
        }
    }
}

/// Ответ, который помнит полоса.
pub trait Cached: Clone + PartialEq + Send + 'static {
    /// Сколько таких ответов помнит полоса.
    const LIMIT: usize = LIMIT;

    /// Память полосы `lane`; `None` - эта полоса таких ответов не помнит.
    fn memory(caches: &mut Caches, lane: Lane) -> Option<&mut Memory<Self>>;

    /// Помнить ли ответ; отказ не помнится и показанного сохранённого не сменяет.
    fn lasts(&self) -> bool {
        true
    }
}

impl Cached for ServerReply {
    fn memory(caches: &mut Caches, lane: Lane) -> Option<&mut Memory<Self>> {
        match lane {
            Lane::Server(Process(server)) => Some(caches.server.entry(server).or_default()),
            _ => None,
        }
    }

    fn lasts(&self) -> bool {
        self.0.is_ok()
    }
}

impl Cached for FileColors {
    fn memory(caches: &mut Caches, lane: Lane) -> Option<&mut Memory<Self>> {
        (lane == Lane::Highlight).then_some(&mut caches.colors)
    }
}

impl Cached for Grepped {
    const LIMIT: usize = 32;

    fn memory(caches: &mut Caches, lane: Lane) -> Option<&mut Memory<Self>> {
        (lane == Lane::Search).then_some(&mut caches.found)
    }
}

impl Cached for GitSaid {
    fn memory(caches: &mut Caches, lane: Lane) -> Option<&mut Memory<Self>> {
        (lane == Lane::Git).then_some(&mut caches.git)
    }

    fn lasts(&self) -> bool {
        self.0.is_some()
    }
}

type ReplyTo<V> = Arc<dyn Fn(Answer<V>) -> Msg + Send + Sync>;
/// Шаг работы с ходом - сообщение хозяину.
pub(super) type StepTo = Arc<dyn Fn(usize) -> Msg + Send + Sync>;
/// Итог работы на потоке исполнителя: сообщение хозяину.
type Finish = Box<dyn FnOnce(&mut Caches) -> Option<Msg> + Send>;

enum Done {
    Answer(Finish),
    /// Вопрос отправлен, ответ придёт подпиской.
    Sent,
}

type Run = Work<Done>;
/// Сохранённый ответ и работа.
type Begin =
    Box<dyn FnOnce(&mut Caches, RequestId, Sender<Arrival>, &dyn World) -> (Option<Msg>, Run)>;

/// Запрос до постановки в полосу.
pub struct Start {
    lane: Lane,
    alive: Arc<()>,
    slot: Option<Slot>,
    keep: bool,
    sign: Option<Sign>,
    begin: Begin,
    /// Отказ хозяину.
    lost: Box<dyn FnOnce() -> Msg + Send>,
}

impl Start {
    pub(super) fn new<V: Send + 'static>(query: Query<V>, reply: ReplyTo<V>) -> Self {
        Self::stepped(query, None, reply)
    }

    /// Запрос, шаги которого приходят хозяину сообщениями `step`.
    pub(super) fn stepped<V: Send + 'static>(
        query: Query<V>,
        step: Option<StepTo>,
        reply: ReplyTo<V>,
    ) -> Self {
        let Query {
            lane,
            alive,
            slot,
            keep,
            sign,
            job,
            recall,
        } = query;
        let lost = reply.clone();
        let begin: Begin = Box::new(move |caches, id, sender, world| {
            let ([shown, known], remember) = recall
                .map(|recall| recall(caches, lane))
                .map_or(([None, None], None), |(known, remember)| {
                    (known, Some(remember))
                });
            let first = shown.map(|value| reply(Answer::Cached(value)));
            let finish = move |value: V| -> Finish {
                Box::new(move |caches| {
                    let fresh = match remember {
                        Some(remember) => remember(caches, value)?,
                        None => value,
                    };

                    Some(reply(Answer::Fresh(fresh)))
                })
            };
            let run: Run = match job {
                Job::Here(job) => Box::new(move |world| Done::Answer(finish(job(world)))),
                Job::Again(job) => Box::new(move |world| Done::Answer(finish(job(world, known)))),
                Job::Ahead(ask) => {
                    let wait = ask(world);

                    Box::new(move |_| Done::Answer(finish(wait())))
                }
                Job::Stepped(job) => Box::new(move |world| {
                    let step = |number| {
                        if let Some(step) = &step {
                            // Исполнителя нет: слушать некому.
                            let _ = sender.send(Arrival::Step(id, step(number)));
                        }
                    };

                    Done::Answer(finish(job(world, &step)))
                }),
                Job::Sent(send) => Box::new(move |world| {
                    let answer = move |value| {
                        // Исполнителя нет: слушать некому.
                        let _ = sender.send(Arrival::Reply(id, finish(value)));
                    };
                    send(
                        world,
                        Later {
                            id,
                            send: Box::new(answer),
                        },
                    );

                    Done::Sent
                }),
            };

            (first, run)
        });

        Start {
            lane,
            alive,
            slot,
            keep,
            sign,
            begin,
            lost: Box::new(move || lost(Answer::Failed)),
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

/// Пришедшее от `World` само.
pub(super) enum Arrival {
    /// Значение подписки: сообщение хозяину.
    Item(SubId, Msg),
    /// Ответ на отправленный вопрос.
    Reply(RequestId, Finish),
    /// Шаг работы с ходом: сообщение хозяину, пока работа не снята и не кончена.
    Step(RequestId, Msg),
}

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

    /// Полоса процесса.
    pub fn lane(&self) -> Lane {
        Lane::Server(Process(self.id))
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
                let _ = sender.send(Arrival::Item(id, item(it)));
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

/// Вопрос службе: кто спросил и с каким местом, кто отвечает, отказ спросившему.
pub(super) struct Asked {
    pub(super) owner: Part,
    pub(super) service: Part,
    pub(super) slot: Slot,
    pub(super) gone: Msg,
}

pub(super) enum WorkOp {
    Start {
        id: RequestId,
        owner: Part,
        start: Start,
    },
    Tell {
        lane: Lane,
        touch: Touch,
        run: Work<()>,
    },
    /// Ответы памяти полосы `lane` о том, что назвал `touch`, устарели.
    Outdate {
        lane: Lane,
        touch: Touch,
    },
    Ask {
        id: AskId,
        asked: Asked,
    },
    /// Вопрос, который ждёт у службы, - работой от имени спросившего.
    Relay {
        ask: AskId,
        start: Start,
    },
    Cancel {
        owner: Part,
        slot: Slot,
    },
    Open(Opening),
}

struct Request {
    owner: Part,
    _alive: Arc<()>,
    lane: Lane,
    slot: Option<Slot>,
    lost: Box<dyn FnOnce() -> Msg + Send>,
    keep: bool,
    /// Знак и с какого времени он горит.
    sign: Option<(Sign, Instant)>,
    /// Работа взята из полосы.
    taken: bool,
    /// Вопрос ушёл процессу.
    sent: bool,
}

struct Item {
    /// Запрос; `None` - уведомление.
    id: Option<RequestId>,
    keep: bool,
    run: Run,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Item>,
    running: usize,
    /// Сколько из идущих держат окно.
    kept: usize,
}

/// Работа, взятая из полосы.
pub struct Taken {
    id: Option<RequestId>,
    /// Имя места запроса.
    name: Option<&'static str>,
    lane: Lane,
    keep: bool,
    run: Run,
}

/// Конец взятой работы; `None` в `done` - она упала.
pub struct Finished {
    id: Option<RequestId>,
    lane: Lane,
    keep: bool,
    done: Option<Done>,
}

impl Taken {
    pub fn name(&self) -> Option<&'static str> {
        self.name
    }

    pub fn lane(&self) -> Lane {
        self.lane
    }

    /// Исполняет работу; на любом потоке.
    pub fn run(self, world: &dyn World) -> Finished {
        let Taken {
            id,
            lane,
            keep,
            run,
            ..
        } = self;
        let run = std::panic::AssertUnwindSafe(|| run(world));
        let done = std::panic::catch_unwind(run).ok();

        Finished {
            id,
            lane,
            keep,
            done,
        }
    }
}

/// Идёт ли другой запрос того же места в ту же полосу: у полосы, где начатому дают кончиться.
fn busy(table: &BTreeMap<RequestId, Request>, item: &Item) -> bool {
    let Some(request) = item.id.and_then(|id| table.get(&id)) else {
        return false;
    };
    let place = |it: &Request| (it.owner, it.lane, it.slot.clone());

    request.lane.newest_first()
        && request.slot.is_some()
        && table
            .values()
            .any(|it| it.taken && place(it) == place(request))
}

/// Учёт работ, вопросов и подписок по хозяину.
pub(super) struct Works {
    table: BTreeMap<RequestId, Request>,
    asks: BTreeMap<AskId, Asked>,
    lanes: BTreeMap<Lane, Queue>,
    subs: BTreeMap<SubId, Weak<()>>,
    caches: Caches,
    arrivals: Sender<Arrival>,
}

impl Works {
    pub(super) fn new(arrivals: Sender<Arrival>) -> Self {
        Works {
            table: BTreeMap::new(),
            asks: BTreeMap::new(),
            lanes: BTreeMap::new(),
            subs: BTreeMap::new(),
            caches: Caches::default(),
            arrivals,
        }
    }

    /// Исполняет заказанное; что из него сразу следует - в `steps`.
    pub(super) fn apply(&mut self, op: WorkOp, world: &dyn World, steps: &mut Vec<Step>) {
        match op {
            WorkOp::Start { id, owner, start } => self.begin(id, owner, start, world, steps),
            WorkOp::Tell { lane, touch, run } => {
                if !self.open(lane) {
                    return;
                }
                self.caches.touch(lane, touch);
                let run = Box::new(move |world: &dyn World| {
                    run(world);

                    Done::Sent
                });
                self.lanes.entry(lane).or_default().waiting.push_back(Item {
                    id: None,
                    keep: false,
                    run,
                });
            }
            WorkOp::Outdate { lane, touch } => self.caches.touch(lane, touch),
            WorkOp::Ask { id, asked } => {
                self.vacate(asked.owner, &asked.slot, |_| false, world, steps);
                self.asks.insert(id, asked);
            }
            WorkOp::Relay { ask, mut start } => {
                if let Some(asked) = self.asks.remove(&ask) {
                    start.slot = Some(asked.slot);
                    self.begin(RequestId(ask.0), asked.owner, start, world, steps);
                }
            }
            WorkOp::Cancel { owner, slot } => {
                self.vacate(owner, &slot, |_| false, world, steps);
            }
            WorkOp::Open(open) => {
                if open.alive.strong_count() > 0 {
                    self.subs.insert(open.id, open.alive);
                    (open.open)(world, self.arrivals.clone());
                }
            }
        }
    }

    /// Принимает ли полоса работу.
    fn open(&self, lane: Lane) -> bool {
        match lane {
            Lane::Server(Process(server)) => self.subs.contains_key(&server),
            _ => true,
        }
    }

    fn begin(
        &mut self,
        id: RequestId,
        owner: Part,
        start: Start,
        world: &dyn World,
        steps: &mut Vec<Step>,
    ) {
        let Start {
            lane,
            alive,
            slot,
            keep,
            sign,
            begin,
            lost,
        } = start;
        if let Some(slot) = &slot {
            let going = |it: &Request| it.taken && it.lane == lane && lane.newest_first();
            self.vacate(owner, slot, going, world, steps);
        }
        if !self.open(lane) {
            return steps.push(Step::Msg(lost()));
        }
        let (first, run) = begin(&mut self.caches, id, self.arrivals.clone(), world);
        steps.extend(first.map(|msg| Step::Ready { id, msg }));
        let request = Request {
            owner,
            _alive: alive,
            lane,
            slot,
            lost,
            keep,
            sign: sign.map(|sign| (sign, world.now())),
            taken: false,
            sent: false,
        };
        self.table.insert(id, request);
        let item = Item {
            id: Some(id),
            keep,
            run,
        };
        let waiting = &mut self.lanes.entry(lane).or_default().waiting;
        match lane.newest_first() {
            true => waiting.push_front(item),
            false => waiting.push_back(item),
        }
    }

    /// Освобождает место: запрос, кроме `but` и меняющего мир, и вопрос, которые его держат, сняты.
    fn vacate(
        &mut self,
        owner: Part,
        slot: &Slot,
        but: impl Fn(&Request) -> bool,
        world: &dyn World,
        steps: &mut Vec<Step>,
    ) {
        self.drop_requests(
            |it| it.owner == owner && it.slot.as_ref() == Some(slot) && !it.keep && !but(it),
            world,
        );
        let closed = self
            .asks
            .extract_if(.., |_, it| it.owner == owner && it.slot == *slot);
        steps.extend(closed.filter_map(|(id, it)| withdrawn(it.service, id).map(Step::Msg)));
    }

    fn drop_requests(&mut self, dropped: impl Fn(&Request) -> bool, world: &dyn World) {
        for (id, request) in self.table.extract_if(.., |_, it| dropped(it)) {
            if let Lane::Server(Process(server)) = request.lane
                && request.sent
            {
                world.withdraw(server, id);
            }
        }
        let table = &self.table;
        for queue in self.lanes.values_mut() {
            queue
                .waiting
                .retain(|it| it.id.is_none_or(|id| table.contains_key(&id)));
        }
    }

    /// Хозяин сброшен: его запросы, кроме меняющих мир, и вопросы сняты, вопросам к нему -
    /// `Gone`.
    pub(super) fn forget(&mut self, part: Part, world: &dyn World) -> Vec<Step> {
        self.drop_requests(|it| it.owner == part && !it.keep, world);
        let closed = self
            .asks
            .extract_if(.., |_, it| it.owner == part || it.service == part);

        closed
            .filter_map(|(id, it)| match it.owner == part {
                true => withdrawn(it.service, id),
                false => Some(it.gone),
            })
            .map(Step::Msg)
            .collect()
    }

    /// Кончает подписки, чьё значение хозяин уронил; запросам в их полосы - отказ.
    pub(super) fn end_dropped(&mut self, world: &dyn World, steps: &mut Vec<Step>) {
        let ended = self
            .subs
            .extract_if(.., |_, alive| alive.strong_count() == 0);
        for (id, _) in ended.collect::<Vec<_>>() {
            let lane = Lane::Server(Process(id));
            self.lanes.remove(&lane);
            self.caches.server.remove(&id);
            world.stop(id);
            let gone = self.table.extract_if(.., |_, it| it.lane == lane);
            steps.extend(gone.map(|(_, it)| Step::Msg((it.lost)())));
        }
    }

    /// Ждёт ли вопрос ответа.
    pub(super) fn asking(&self, id: AskId) -> bool {
        self.asks.contains_key(&id)
    }

    /// Последний ответ дан; `false` - вопрос уже снят.
    pub(super) fn answered(&mut self, id: AskId) -> bool {
        self.asks.remove(&id).is_some()
    }

    /// Не отменён ли запрос.
    pub(super) fn wanted(&self, id: RequestId) -> bool {
        self.table.contains_key(&id)
    }

    /// Следующие работы полос в пределах их параллельности.
    pub(super) fn take(&mut self) -> Vec<Taken> {
        let (table, mut taken) = (&mut self.table, Vec::new());
        for (&lane, queue) in &mut self.lanes {
            while queue.running < lane.limit()
                && let Some(next) = queue.waiting.iter().position(|it| !busy(table, it))
                && let Some(Item { id, keep, run }) = queue.waiting.remove(next)
            {
                queue.running += 1;
                queue.kept += usize::from(keep);
                let mut request = id.and_then(|id| table.get_mut(&id));
                if let Some(request) = &mut request {
                    request.taken = true;
                }
                taken.push(Taken {
                    id,
                    name: request.and_then(|it| Some(it.slot.as_ref()?.name)),
                    lane,
                    keep,
                    run,
                });
            }
        }

        taken
    }

    /// Знаки работ по порядку; у вида работ - с начала первой.
    pub(super) fn signs(&self) -> Vec<(Sign, Instant)> {
        let mut signs: Vec<(Sign, Instant)> = Vec::new();
        for (sign, since) in self.table.values().filter_map(|it| it.sign) {
            if !signs.iter().any(|(known, _)| *known == sign) {
                signs.push((sign, since));
            }
        }

        signs
    }

    /// Есть ли работы, до конца которых окно не закрывается.
    pub(super) fn keeping(&self) -> bool {
        let keeps = |queue: &Queue| queue.kept > 0 || queue.waiting.iter().any(|it| it.keep);

        self.lanes.values().any(keeps)
    }

    /// Конец работы: сообщение хозяину; у отменённой и у отправки - ничего.
    pub(super) fn finished(&mut self, done: Finished, world: &dyn World) -> Option<Msg> {
        if let Some(queue) = self.lanes.get_mut(&done.lane) {
            queue.running -= 1;
            queue.kept -= usize::from(done.keep);
        }
        let id = done.id?;
        match done.done {
            Some(Done::Answer(finish)) => {
                self.table.remove(&id)?;

                finish(&mut self.caches)
            }
            Some(Done::Sent) => {
                match (self.table.get_mut(&id), done.lane) {
                    (Some(request), _) => request.sent = true,
                    (None, Lane::Server(Process(server))) => world.withdraw(server, id),
                    (None, _) => {}
                }

                None
            }
            None => Some((self.table.remove(&id)?.lost)()),
        }
    }

    /// Пришедшее само: сообщение хозяину; от конченой подписки и отменённому вопросу - ничего.
    pub(super) fn arrived(&mut self, arrival: Arrival) -> Option<Msg> {
        match arrival {
            Arrival::Item(id, msg) => self.subs.contains_key(&id).then_some(msg),
            Arrival::Step(id, msg) => self.table.contains_key(&id).then_some(msg),
            Arrival::Reply(id, finish) => {
                self.table.remove(&id)?;

                finish(&mut self.caches)
            }
        }
    }

    /// Открытые подписки.
    #[cfg(test)]
    pub(super) fn subs(&self) -> Vec<SubId> {
        self.subs.keys().copied().collect()
    }
}
