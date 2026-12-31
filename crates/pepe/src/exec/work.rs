//! Работы вне потока исполнителя: очереди, запросы к ним, вопросы, подписки и сохранённые ответы.

mod cache;
mod subscription;
mod works;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Weak, mpsc::Sender},
};

use pepe_ui::text::UiText;

use super::{ComponentId, Msg, ask::QuestionId};
use crate::{
    exec::view::WorkRank,
    system::{ClipboardRead, System},
};
pub use cache::{AnswerCache, AnswerCaches, CacheableAnswer, DependsOn, Invalidation};
pub(super) use subscription::{BackgroundMessage, NewSubscription};
pub use subscription::{Subscription, SubscriptionId, SubscriptionSender, SubscriptionSource};
pub(super) use works::Works;
pub use works::{FinishedWork, RunnableWork};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorkQueue {
    Reads,
    /// Запись файлов, по одной за раз.
    Writes,
    /// Запись и удаление аварийных копий, по одному за раз. Очередь своя, чтобы запись файла не
    /// ждала копии.
    Rescue,
    /// Разбор текстов.
    Highlight,
    /// Поиск и установка программ, вызовы программ системы.
    Programs,
    /// Обход файлов проекта и поиск в них и в тексте.
    Search,
    /// Создание, перенос и удаление файлов. Очередь своя, потому что копия большой директории длится
    /// минутами и не должна задерживать запись.
    FileOps,
    /// Чтение буфера обмена, по одному за раз.
    Clipboard,
    /// Отправка уведомлений и вопросов процессу сервера языка, по одному за раз.
    Process(ProcessQueue),
    Git,
    /// Команды git, которые меняют репозиторий, по одной за раз.
    GitWrites,
    /// Обращения к связке ключей, по одному за раз: иначе в ней остался бы не последний токен.
    Keyring,
    /// Установка программ, по одной за раз: менеджер пакетов занят, пока ставит прежнюю.
    Installs,
    /// Окна, которые открыло это окно: работа ждёт, пока окно закроют.
    Windows,
    /// Рисование страниц PDF: новые просьбы идут первыми и не ждут чтения файлов.
    PdfPages,
}

/// Процесс, которому принадлежит очередь работ. Создаёт значение только `Subscription`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProcessQueue(SubscriptionId);

impl WorkQueue {
    /// Сколько работ очереди выполняется одновременно.
    pub(crate) fn limit(self) -> usize {
        match self {
            WorkQueue::Reads | WorkQueue::Highlight => 4,
            WorkQueue::PdfPages => 2,
            // Установка сервера языка и чтение веток с сервера длятся минутами и не должны задерживать
            // остальные работы. Отменённые поиски бросают работу на полпути.
            WorkQueue::Programs | WorkQueue::FileOps | WorkQueue::Search | WorkQueue::Git => 16,
            WorkQueue::Writes
            | WorkQueue::GitWrites
            | WorkQueue::Rescue
            | WorkQueue::Clipboard
            | WorkQueue::Keyring
            | WorkQueue::Installs
            | WorkQueue::Process(_) => 1,
            WorkQueue::Windows => usize::MAX,
        }
    }

    /// Очередь, где новая работа идёт первой, а повторный запрос отменяет прежний, только если тот
    /// ещё не начат: начатый доводят до конца, и его ответ приходит. Два запроса одного места
    /// одновременно не выполняются.
    fn is_newest_first(self) -> bool {
        matches!(self, WorkQueue::Highlight | WorkQueue::PdfPages)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer<V> {
    /// Сохранённый ответ. Если свежий от него отличается, он придёт следом.
    Cached(V),
    Fresh(V),
    /// Работа запаниковала, её очереди нет или отвечающий отказал.
    Failed,
}

/// Место запроса: новый запрос или вопрос владельца с тем же местом отменяет прежний.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestSlot {
    pub name: &'static str,
    pub path: Option<PathBuf>,
    /// Номер места в файле, например страницы.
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

/// Чем запрос показан в строке состояния.
#[derive(Clone, Copy, Debug)]
pub struct ShownQuery {
    pub(super) label: UiText,
    pub(super) rank: WorkRank,
}

/// Право дать ответ процесса на отправленный ему вопрос.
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

    /// То же право для ответа другого типа. Его переводит `convert` - на том потоке, где ответ
    /// пришёл.
    pub fn map<U>(self, convert: impl FnOnce(U) -> V + Send + 'static) -> PendingReply<U>
    where
        V: 'static,
    {
        let send = self.send;

        PendingReply {
            id: self.id,
            send: Box::new(move |value| send(convert(value))),
        }
    }
}

type WorkFn<T> = Box<dyn FnOnce(&dyn System) -> T + Send>;

type RevalidateFn<V> = Box<dyn FnOnce(&dyn System, Option<V>) -> V + Send>;

/// Ждёт ответа на уже отправленную просьбу.
type WaitFn<V> = Box<dyn FnOnce() -> V + Send>;
type StartThenWaitFn<V> = Box<dyn FnOnce(&dyn System) -> WaitFn<V>>;
type AskProcessFn<V> = Box<dyn FnOnce(&dyn System, PendingReply<V>) + Send>;
type ProgressFn<V> = Box<dyn FnOnce(&dyn System, &dyn Fn(usize)) -> V + Send>;

enum QueryJob<V> {
    /// Ответ - то, что вернула работа.
    Run(WorkFn<V>),
    /// То же, но работа получает и сохранённый ответ.
    Revalidate(RevalidateFn<V>),
    /// Просьба уходит системе, когда работа встаёт в очередь, а поток работы ждёт ответа.
    StartThenWait(StartThenWaitFn<V>),
    /// Работа только отправляет вопрос, ответ придёт позже.
    AskProcess(AskProcessFn<V>),
    /// Ответ - то, что вернула работа, а до него владельцу приходит её ход.
    WithProgress(ProgressFn<V>),
}

/// Ищет сохранённый ответ: один экземпляр для спросившего, другой для работы. Возвращает и то, чем
/// сохранить свежий.
type LookupCacheFn<V> =
    Box<dyn FnOnce(&mut AnswerCaches, WorkQueue) -> ([Option<V>; 2], StoreInCacheFn<V>)>;
/// Сохраняет свежий ответ; `None` - спросивший уже получил такой же сохранённый.
type StoreInCacheFn<V> = Box<dyn FnOnce(&mut AnswerCaches, V) -> Option<V> + Send>;

/// Говорит работе, нужен ли ещё её ответ. Если запрос отменён или заменён, работу можно бросить.
pub struct CancelToken(Weak<()>);

impl CancelToken {
    pub fn is_needed(&self) -> bool {
        self.0.strong_count() > 0
    }
}

/// То, что живо, пока запрос не отменён, и признак отмены для работы.
fn cancellation() -> (Arc<()>, CancelToken) {
    let cancel_guard = Arc::new(());
    let cancel_token = CancelToken(Arc::downgrade(&cancel_guard));

    (cancel_guard, cancel_token)
}

pub struct Query<V> {
    queue: WorkQueue,
    /// Живо, пока запрос не отменён: по нему об отмене узнаёт `CancelToken`.
    cancel_guard: Arc<()>,
    slot: Option<RequestSlot>,
    must_finish: bool,
    stops_on_exit: bool,
    shown: Option<ShownQuery>,
    job: QueryJob<V>,
    cache_lookup: Option<LookupCacheFn<V>>,
}

impl<V> Query<V> {
    pub fn new(queue: WorkQueue, run: impl FnOnce(&dyn System) -> V + Send + 'static) -> Self {
        Self::with(queue, QueryJob::Run(Box::new(run)))
    }

    /// Долгая работа, которая прекращается, когда её ответ больше не нужен.
    pub fn cancellable(
        queue: WorkQueue,
        run: impl FnOnce(&dyn System, &CancelToken) -> V + Send + 'static,
    ) -> Self {
        let (cancel_guard, cancel_token) = cancellation();
        let job = QueryJob::Run(Box::new(move |system: &dyn System| {
            run(system, &cancel_token)
        }));

        Query {
            cancel_guard,
            ..Self::with(queue, job)
        }
    }

    /// Долгая работа, которая сообщает свой ход: номер начатого шага или сколько уже сделано. Число
    /// она отдаёт в свой второй аргумент, и оно приходит владельцу сообщением до ответа
    /// (`Cx::query_with_progress`), если работу не отменили. Об отмене говорит третий аргумент.
    pub fn with_progress(
        queue: WorkQueue,
        run: impl FnOnce(&dyn System, &dyn Fn(usize), &CancelToken) -> V + Send + 'static,
    ) -> Self {
        let (cancel_guard, cancel_token) = cancellation();
        let job: ProgressFn<V> = Box::new(move |system, report| run(system, report, &cancel_token));

        Query {
            cancel_guard,
            ..Self::with(queue, QueryJob::WithProgress(job))
        }
    }

    /// Вопрос процессу подписки.
    pub fn to_process(
        subscription: &Subscription,
        send: impl FnOnce(&dyn System, PendingReply<V>) + Send + 'static,
    ) -> Self {
        Self::with(subscription.queue(), QueryJob::AskProcess(Box::new(send)))
    }

    /// Вопрос `question`, сохранённый ответ на который годится, пока не сменилось `depends_on`.
    /// Работа получает сохранённый ответ и возвращает его же или новый.
    pub fn revalidating(
        queue: WorkQueue,
        (depends_on, question): (DependsOn, String),
        run: impl FnOnce(&dyn System, Option<V>) -> V + Send + 'static,
    ) -> Self
    where
        V: CacheableAnswer,
    {
        Self::with(queue, QueryJob::Revalidate(Box::new(run))).cached_for(depends_on, question)
    }

    fn with(queue: WorkQueue, job: QueryJob<V>) -> Self {
        Query {
            queue,
            cancel_guard: Arc::new(()),
            slot: None,
            must_finish: queue == WorkQueue::Writes,
            stops_on_exit: false,
            shown: None,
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

    /// Делает работу обязательной: её не отменяют ни `cancel`, ни новый запрос на её месте, ни
    /// сброс владельца, итог всегда приходит, а окно ждёт её конца. В очереди записи обязательны
    /// все работы.
    pub fn must_finish(self) -> Self {
        Query {
            must_finish: true,
            ..self
        }
    }

    /// При закрытии окна обязательная работа узнаёт от `CancelToken`, что её ответ не нужен:
    /// остаётся только убрать за собой.
    pub fn stops_on_exit(self) -> Self {
        Query {
            stops_on_exit: true,
            ..self
        }
    }

    /// Показывает работу с подписью `label`, пока она не кончена и не отменена.
    pub fn shown(self, label: UiText, rank: WorkRank) -> Self {
        Query {
            shown: Some(ShownQuery { label, rank }),
            ..self
        }
    }

    /// Сохраняет ответ на `question` в очереди работ; он годится, пока не сменилось `depends_on`.
    pub fn cached_for(self, depends_on: DependsOn, question: String) -> Self
    where
        V: CacheableAnswer,
    {
        let lookup_cache: LookupCacheFn<V> = Box::new(move |caches, queue| {
            let Some(answer_cache) = V::answer_cache(caches, queue) else {
                return ([None, None], Box::new(|_, fresh| Some(fresh)));
            };
            let version = answer_cache.version(&depends_on);
            let cache_key = (question, depends_on, version);
            let cached = answer_cache.cache.get(&cache_key);
            let shown_answer = cached.clone();
            let store = move |caches: &mut AnswerCaches, fresh: V| {
                if !fresh.is_cacheable() {
                    return shown_answer.is_none().then_some(fresh);
                }
                if let Some(answer_cache) = V::answer_cache(caches, queue) {
                    answer_cache
                        .cache
                        .put(cache_key, fresh.clone(), V::CACHE_LIMIT);
                }

                (shown_answer.as_ref() != Some(&fresh)).then_some(fresh)
            };

            ([cached.clone(), cached], Box::new(store))
        });

        Query {
            cache_lookup: Some(lookup_cache),
            ..self
        }
    }
}

impl Query<ClipboardRead> {
    pub fn paste() -> Self {
        Self::with(
            WorkQueue::Clipboard,
            QueryJob::StartThenWait(Box::new(|system| system.paste())),
        )
    }
}

type ReplyFn<V> = Arc<dyn Fn(Answer<V>) -> Msg + Send + Sync>;
/// Делает из номера шага сообщение владельцу.
pub(super) type ProgressReplyFn = Arc<dyn Fn(usize) -> Msg + Send + Sync>;
/// Исполняется на потоке исполнителя: сохраняет ответ и делает из него сообщение владельцу.
type FinishFn = Box<dyn FnOnce(&mut AnswerCaches) -> Option<Msg> + Send>;

enum WorkOutcome {
    Answer(FinishFn),
    /// Вопрос отправлен, ответ придёт как `BackgroundMessage::Reply`.
    Sent,
}

type RunFn = WorkFn<WorkOutcome>;
/// Возвращает сообщение с сохранённым ответом, если он есть, и саму работу.
type BeginFn = Box<
    dyn FnOnce(
        &mut AnswerCaches,
        RequestId,
        Sender<BackgroundMessage>,
        &dyn System,
    ) -> (Option<Msg>, RunFn),
>;

/// Запрос, готовый встать в очередь работ.
pub struct PreparedQuery {
    queue: WorkQueue,
    cancel_guard: Arc<()>,
    slot: Option<RequestSlot>,
    must_finish: bool,
    stops_on_exit: bool,
    shown: Option<ShownQuery>,
    begin: BeginFn,
    /// Сообщение владельцу об отказе.
    on_failure: Box<dyn FnOnce() -> Msg + Send>,
}

impl PreparedQuery {
    pub(super) fn new<V: Send + 'static>(query: Query<V>, reply: ReplyFn<V>) -> Self {
        Self::with_progress(query, None, reply)
    }

    /// Запрос, ход которого приходит владельцу сообщениями `step_msg`.
    pub(super) fn with_progress<V: Send + 'static>(
        query: Query<V>,
        step_msg: Option<ProgressReplyFn>,
        reply: ReplyFn<V>,
    ) -> Self {
        let Query {
            queue,
            cancel_guard,
            slot,
            must_finish,
            stops_on_exit,
            shown,
            job,
            cache_lookup,
        } = query;
        let failure_reply = reply.clone();
        let begin: BeginFn = Box::new(move |caches, id, sender, system| {
            let ([shown_answer, cached], store) = cache_lookup
                .map(|cache_lookup| cache_lookup(caches, queue))
                .map_or(([None, None], None), |(answers, store)| {
                    (answers, Some(store))
                });
            let cached_msg = shown_answer.map(|value| reply(Answer::Cached(value)));
            let finish = move |value: V| -> FinishFn {
                Box::new(move |caches| {
                    let fresh = match store {
                        Some(store) => store(caches, value)?,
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
                    Box::new(move |system| WorkOutcome::Answer(finish(job(system, cached))))
                }
                QueryJob::StartThenWait(start) => {
                    let wait = start(system);

                    Box::new(move |_| WorkOutcome::Answer(finish(wait())))
                }
                QueryJob::WithProgress(job) => Box::new(move |system| {
                    let report_step = |number| {
                        if let Some(step_msg) = &step_msg {
                            // Ошибка значит, что исполнителя уже нет.
                            let _ = sender.send(BackgroundMessage::Progress(id, step_msg(number)));
                        }
                    };

                    WorkOutcome::Answer(finish(job(system, &report_step)))
                }),
                QueryJob::AskProcess(send_question) => Box::new(move |system| {
                    let send_reply = move |value| {
                        // Ошибка значит, что исполнителя уже нет.
                        let _ = sender.send(BackgroundMessage::Reply(id, finish(value)));
                    };
                    send_question(
                        system,
                        PendingReply {
                            id,
                            send: Box::new(send_reply),
                        },
                    );

                    WorkOutcome::Sent
                }),
            };

            (cached_msg, run)
        });

        PreparedQuery {
            queue,
            cancel_guard,
            slot,
            must_finish,
            stops_on_exit,
            shown,
            begin,
            on_failure: Box::new(move || failure_reply(Answer::Failed)),
        }
    }
}

/// Вопрос службе, на который ещё не ответили.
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
    /// Сохранённые ответы очереди `queue`, названные `invalidation`, устарели.
    Invalidate {
        queue: WorkQueue,
        invalidation: Invalidation,
    },
    Ask {
        id: QuestionId,
        question: Box<OpenQuestion>,
    },
    /// На вопрос службе отвечает запрос от имени спросившего.
    AnswerWithQuery {
        question: QuestionId,
        query: PreparedQuery,
    },
    Cancel {
        owner: ComponentId,
        slot: RequestSlot,
    },
    Show {
        owner: ComponentId,
        slot: RequestSlot,
        shown: ShownQuery,
    },
    Subscribe(NewSubscription),
}
