//! Работа: полосы, запросы, вопросы, подписки, кэш ответов.

mod cache;
mod sub;
mod works;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Weak, mpsc::Sender},
};

use super::{Msg, Part, ask::AskId};
pub use crate::list::Sign;
use crate::world::{Pasted, World};
pub use cache::{About, Cached, Caches, Memory, Touch};
pub(super) use sub::{Arrival, Opening};
pub use sub::{Feed, Stream, Sub, SubId};
pub(super) use works::Works;
pub use works::{Finished, Taken};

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
