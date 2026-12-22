//! Работа: очереди работ, запросы, вопросы, подписки, кэш ответов.

mod cache;
mod subscription;
mod works;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Weak, mpsc::Sender},
};

use super::{ComponentId, Msg, ask::QuestionId};
pub use crate::registry::WorkIndicator;
use crate::system::{ClipboardRead, System};
pub use cache::{AnswerCache, AnswerCaches, CacheableAnswer, DependsOn, Invalidation};
pub(super) use subscription::{BackgroundMessage, NewSubscription};
pub use subscription::{Subscription, SubscriptionId, SubscriptionSender, SubscriptionSource};
pub(super) use works::Works;
pub use works::{FinishedWork, RunnableWork};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorkQueue {
    /// Чтение файлов.
    Reads,
    /// Запись файлов: по порядку.
    Writes,
    /// Разбор текстов.
    Highlight,
    /// Поиск и установка программ, просьбы системе.
    Programs,
    /// Обход файлов проекта и поиск в них и в тексте.
    Search,
    /// Создание, перенос, корзина: копия большой папки длится минутами и записи не держит.
    FileOps,
    /// Чтение буфера обмена: по порядку.
    Clipboard,
    /// Отправка уведомлений и вопросов процессу сервера языка: по порядку.
    Process(ProcessQueue),
    /// Команды git проекта.
    Git,
    /// Рисование страниц PDF: свежие просьбы первыми, чтения файлов не ждут.
    PdfPages,
}

/// Процесс очереди работ; строит только `Subscription`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProcessQueue(SubscriptionId);

impl WorkQueue {
    /// Сколько работ очереди идёт сразу.
    fn limit(self) -> usize {
        match self {
            WorkQueue::Reads | WorkQueue::Highlight => 4,
            WorkQueue::PdfPages => 2,
            // Установка длится минутами и остальных не держит, отменённые поиски бросаются
            // с полпути.
            // Ветки с сервера читаются минутами и авторов строк не держат.
            WorkQueue::Programs | WorkQueue::FileOps | WorkQueue::Search | WorkQueue::Git => 16,
            WorkQueue::Writes | WorkQueue::Clipboard | WorkQueue::Process(_) => 1,
        }
    }

    /// Новое идёт первым, а повторный запрос вытесняет только стоящий в очереди: начатому дают
    /// кончиться, и его ответ доходит. Два запроса одного места сразу не идут.
    fn newest_first(self) -> bool {
        matches!(self, WorkQueue::Highlight | WorkQueue::PdfPages)
    }
}

/// Ответ на запрос.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer<V> {
    /// Сохранённый ответ; свежий, если он другой, - следом.
    Cached(V),
    Fresh(V),
    /// Поток запаниковал, очереди работ нет или отвечающий отказал.
    Failed,
}

/// Место запроса: повторный запрос или вопрос владельца с тем же местом отменяет прежний.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestSlot {
    pub name: &'static str,
    pub path: Option<PathBuf>,
    /// Номер места у файла: страница.
    pub index: usize,
}

impl RequestSlot {
    pub const fn new(name: &'static str) -> Self {
        RequestSlot {
            name,
            path: None,
            index: 0,
        }
    }

    pub fn for_file(name: &'static str, path: &Path) -> Self {
        Self::indexed(name, path, 0)
    }

    /// Место номер `index` у файла `path`.
    pub fn indexed(name: &'static str, path: &Path, index: usize) -> Self {
        RequestSlot {
            name,
            path: Some(path.to_owned()),
            index,
        }
    }
}

/// Номер запроса у исполнителя и у `System`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RequestId(pub(super) u64);

/// Место для ответа процесса на отправленный вопрос.
pub struct PendingReply<V> {
    id: RequestId,
    send: Box<dyn FnOnce(V) + Send>,
}

impl<V> PendingReply<V> {
    pub fn id(&self) -> RequestId {
        self.id
    }

    pub fn send(self, value: V) {
        (self.send)(value);
    }

    /// То же место для ответа, который читает `read`: там, где ответ пришёл.
    pub fn map<U>(self, read: impl FnOnce(U) -> V + Send + 'static) -> PendingReply<U>
    where
        V: 'static,
    {
        let send = self.send;

        PendingReply {
            id: self.id,
            send: Box::new(move |value| send(read(value))),
        }
    }
}

type WorkFn<T> = Box<dyn FnOnce(&dyn System) -> T + Send>;

type RevalidateFn<V> = Box<dyn FnOnce(&dyn System, Option<V>) -> V + Send>;

/// Ожидание ответа на поданную просьбу.
type WaitFn<V> = Box<dyn FnOnce() -> V + Send>;
type StartThenWaitFn<V> = Box<dyn FnOnce(&dyn System) -> WaitFn<V>>;
type AskProcessFn<V> = Box<dyn FnOnce(&dyn System, PendingReply<V>) + Send>;
type ProgressFn<V> = Box<dyn FnOnce(&dyn System, &dyn Fn(usize)) -> V + Send>;

enum QueryJob<V> {
    /// Ответ - итог работы.
    Run(WorkFn<V>),
    /// То же, но работа видит сохранённый ответ.
    Revalidate(RevalidateFn<V>),
    /// Просьба уходит системе, когда работа встаёт в очередь, поток ждёт ответа.
    StartThenWait(StartThenWaitFn<V>),
    /// Работа - отправка, ответ придёт позже.
    AskProcess(AskProcessFn<V>),
    /// Ответ - итог работы, номера шагов по ходу приходят владельцу раньше него.
    WithProgress(ProgressFn<V>),
}

/// Сохранённый ответ - спросившему и работе - и запоминание свежего.
type LookupCacheFn<V> =
    Box<dyn FnOnce(&mut AnswerCaches, WorkQueue) -> ([Option<V>; 2], StoreInCacheFn<V>)>;
/// Свежий ответ запомнен; `None` - он совпал с показанным сохранённым.
type StoreInCacheFn<V> = Box<dyn FnOnce(&mut AnswerCaches, V) -> Option<V> + Send>;

/// Нужен ли ещё ответ: запрос отменён или заменён - работа бросается на полпути.
pub struct CancelToken(Weak<()>);

impl CancelToken {
    pub fn is_needed(&self) -> bool {
        self.0.strong_count() > 0
    }
}

pub struct Query<V> {
    queue: WorkQueue,
    /// Живо, пока запрос в таблице работ: по нему работа узнаёт, что её отменили.
    needed: Arc<()>,
    slot: Option<RequestSlot>,
    must_finish: bool,
    indicator: Option<WorkIndicator>,
    job: QueryJob<V>,
    cache_lookup: Option<LookupCacheFn<V>>,
}

impl<V> Query<V> {
    pub fn new(queue: WorkQueue, run: impl FnOnce(&dyn System) -> V + Send + 'static) -> Self {
        Self::with(queue, QueryJob::Run(Box::new(run)))
    }

    /// Долгая работа, которая бросается, когда её ответ больше не нужен.
    pub fn cancellable(
        queue: WorkQueue,
        run: impl FnOnce(&dyn System, &CancelToken) -> V + Send + 'static,
    ) -> Self {
        let needed = Arc::new(());
        let wanted = CancelToken(Arc::downgrade(&needed));
        let job = QueryJob::Run(Box::new(move |system: &dyn System| run(system, &wanted)));

        Query {
            needed,
            ..Self::with(queue, job)
        }
    }

    /// Работа с ходом: номер каждого начатого шага она отдаёт в `step`, номера приходят владельцу
    /// сообщениями до ответа (`Cx::query_with_progress`); у отменённой работы - не приходят.
    pub fn with_progress(
        queue: WorkQueue,
        run: impl FnOnce(&dyn System, &dyn Fn(usize)) -> V + Send + 'static,
    ) -> Self {
        Self::with(queue, QueryJob::WithProgress(Box::new(run)))
    }

    /// Вопрос процессу подписки `sub`.
    pub fn to_process(
        sub: &Subscription,
        send: impl FnOnce(&dyn System, PendingReply<V>) + Send + 'static,
    ) -> Self {
        Self::with(sub.queue(), QueryJob::AskProcess(Box::new(send)))
    }

    /// Вопрос `question` о `about`, ответ на который помнит очередь работ `queue`; годится ли
    /// сохранённый, решает работа: она отдаёт его же или новый.
    pub fn revalidating(
        queue: WorkQueue,
        (about, question): (DependsOn, String),
        run: impl FnOnce(&dyn System, Option<V>) -> V + Send + 'static,
    ) -> Self
    where
        V: CacheableAnswer,
    {
        Self::with(queue, QueryJob::Revalidate(Box::new(run))).cached_for(about, question)
    }

    fn with(queue: WorkQueue, job: QueryJob<V>) -> Self {
        Query {
            queue,
            needed: Arc::new(()),
            slot: None,
            must_finish: queue == WorkQueue::Writes,
            indicator: None,
            job,
            cache_lookup: None,
        }
    }

    pub fn in_slot(self, slot: RequestSlot) -> Self {
        Query {
            slot: Some(slot),
            ..self
        }
    }

    /// Работа должна дойти до конца: ни отмена, ни повтор на её месте, ни сброс владельца её не
    /// отменяют, итог приходит, окно ждёт её конца. У очереди записи - всегда.
    pub fn must_finish(self) -> Self {
        Query {
            must_finish: true,
            ..self
        }
    }

    /// Пока работа не кончена и не отменена, показан значок `indicator`.
    pub fn indicator(self, indicator: WorkIndicator) -> Self {
        Query {
            indicator: Some(indicator),
            ..self
        }
    }

    /// Ответ на `question` о `about` помнит очередь работ.
    pub fn cached_for(self, about: DependsOn, question: String) -> Self
    where
        V: CacheableAnswer,
    {
        let recall: LookupCacheFn<V> = Box::new(move |caches, queue| {
            let Some(memory) = V::answer_cache(caches, queue) else {
                return ([None, None], Box::new(|_, fresh| Some(fresh)));
            };
            let version = memory.version(&about);
            let key = (question, about, version);
            let known = memory.cache.get(&key);
            let shown = known.clone();
            let remember = move |caches: &mut AnswerCaches, fresh: V| {
                if !fresh.is_cacheable() {
                    return shown.is_none().then_some(fresh);
                }
                if let Some(memory) = V::answer_cache(caches, queue) {
                    memory.cache.put(key, fresh.clone(), V::CACHE_LIMIT);
                }

                (shown.as_ref() != Some(&fresh)).then_some(fresh)
            };

            ([known.clone(), known], Box::new(remember))
        });

        Query {
            cache_lookup: Some(recall),
            ..self
        }
    }
}

impl Query<ClipboardRead> {
    /// Чтение буфера обмена.
    pub fn paste() -> Self {
        Self::with(
            WorkQueue::Clipboard,
            QueryJob::StartThenWait(Box::new(|system| system.paste())),
        )
    }
}

type ReplyFn<V> = Arc<dyn Fn(Answer<V>) -> Msg + Send + Sync>;
/// Шаг работы с ходом - сообщение владельцу.
pub(super) type ProgressReplyFn = Arc<dyn Fn(usize) -> Msg + Send + Sync>;
/// Итог работы на потоке исполнителя: сообщение владельцу.
type FinishFn = Box<dyn FnOnce(&mut AnswerCaches) -> Option<Msg> + Send>;

enum WorkOutcome {
    Answer(FinishFn),
    /// Вопрос отправлен, ответ придёт подпиской.
    Sent,
}

type RunFn = WorkFn<WorkOutcome>;
/// Сохранённый ответ и работа.
type BeginFn = Box<
    dyn FnOnce(
        &mut AnswerCaches,
        RequestId,
        Sender<BackgroundMessage>,
        &dyn System,
    ) -> (Option<Msg>, RunFn),
>;

/// Запрос до постановки в очередь работ.
pub struct PreparedQuery {
    queue: WorkQueue,
    needed: Arc<()>,
    slot: Option<RequestSlot>,
    must_finish: bool,
    indicator: Option<WorkIndicator>,
    begin: BeginFn,
    /// Отказ владельцу.
    on_failure: Box<dyn FnOnce() -> Msg + Send>,
}

impl PreparedQuery {
    pub(super) fn new<V: Send + 'static>(query: Query<V>, reply: ReplyFn<V>) -> Self {
        Self::with_progress(query, None, reply)
    }

    /// Запрос, шаги которого приходят владельцу сообщениями `step`.
    pub(super) fn with_progress<V: Send + 'static>(
        query: Query<V>,
        step: Option<ProgressReplyFn>,
        reply: ReplyFn<V>,
    ) -> Self {
        let Query {
            queue,
            needed,
            slot,
            must_finish,
            indicator,
            job,
            cache_lookup: recall,
        } = query;
        let lost = reply.clone();
        let begin: BeginFn = Box::new(move |caches, id, sender, system| {
            let ([shown, known], remember) = recall
                .map(|recall| recall(caches, queue))
                .map_or(([None, None], None), |(known, remember)| {
                    (known, Some(remember))
                });
            let first = shown.map(|value| reply(Answer::Cached(value)));
            let finish = move |value: V| -> FinishFn {
                Box::new(move |caches| {
                    let fresh = match remember {
                        Some(remember) => remember(caches, value)?,
                        None => value,
                    };

                    Some(reply(Answer::Fresh(fresh)))
                })
            };
            let run: RunFn = match job {
                QueryJob::Run(job) => {
                    Box::new(move |system| WorkOutcome::Answer(finish(job(system))))
                }
                QueryJob::Revalidate(job) => {
                    Box::new(move |system| WorkOutcome::Answer(finish(job(system, known))))
                }
                QueryJob::StartThenWait(ask) => {
                    let wait = ask(system);

                    Box::new(move |_| WorkOutcome::Answer(finish(wait())))
                }
                QueryJob::WithProgress(job) => Box::new(move |system| {
                    let step = |number| {
                        if let Some(step) = &step {
                            // Исполнителя нет: слушать некому.
                            let _ = sender.send(BackgroundMessage::Progress(id, step(number)));
                        }
                    };

                    WorkOutcome::Answer(finish(job(system, &step)))
                }),
                QueryJob::AskProcess(send) => Box::new(move |system| {
                    let answer = move |value| {
                        // Исполнителя нет: слушать некому.
                        let _ = sender.send(BackgroundMessage::Reply(id, finish(value)));
                    };
                    send(
                        system,
                        PendingReply {
                            id,
                            send: Box::new(answer),
                        },
                    );

                    WorkOutcome::Sent
                }),
            };

            (first, run)
        });

        PreparedQuery {
            queue,
            needed,
            slot,
            must_finish,
            indicator,
            begin,
            on_failure: Box::new(move || lost(Answer::Failed)),
        }
    }
}

/// Вопрос службе: кто спросил и с каким местом, кто отвечает, отказ спросившему.
pub(super) struct OpenQuestion {
    pub(super) owner: ComponentId,
    pub(super) service: ComponentId,
    pub(super) slot: RequestSlot,
    pub(super) on_service_reset: Msg,
}

pub(super) enum WorkOp {
    Start {
        id: RequestId,
        owner: ComponentId,
        query: PreparedQuery,
    },
    Notify {
        queue: WorkQueue,
        invalidation: Invalidation,
        run: WorkFn<()>,
    },
    /// Ответы в кэше очереди `queue` о том, что назвал `invalidation`, устарели.
    Invalidate {
        queue: WorkQueue,
        invalidation: Invalidation,
    },
    Ask {
        id: QuestionId,
        question: OpenQuestion,
    },
    /// Вопрос, который ждёт у службы, - работой от имени спросившего.
    AnswerWithQuery {
        question: QuestionId,
        query: PreparedQuery,
    },
    Cancel {
        owner: ComponentId,
        slot: RequestSlot,
    },
    Subscribe(NewSubscription),
}
