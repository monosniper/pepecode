//! Учёт работ: очереди работ, взятые и конченые работы, вопросы и подписки по владельцу.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Weak, mpsc::Sender},
    time::Instant,
};

use super::{
    AnswerCaches, BackgroundMessage, OpenQuestion, PreparedQuery, ProcessQueue, RequestSlot, RunFn,
    SubscriptionId, WorkIndicator, WorkOp, WorkOutcome, WorkQueue,
};
use crate::{
    exec::{
        ComponentId, Msg,
        ask::QuestionId,
        component::{Step, withdrawn_msg},
        work::RequestId,
    },
    system::System,
};

struct Request {
    owner: ComponentId,
    _alive: Arc<()>,
    queue: WorkQueue,
    slot: Option<RequestSlot>,
    on_failure: Box<dyn FnOnce() -> Msg + Send>,
    must_finish: bool,
    /// Значок и с какого времени он показан.
    indicator: Option<(WorkIndicator, Instant)>,
    /// Работа взята из очереди.
    is_running: bool,
    /// Вопрос ушёл процессу.
    is_sent: bool,
}

struct QueuedWork {
    /// Запрос; `None` - уведомление.
    id: Option<RequestId>,
    must_finish: bool,
    run: RunFn,
}

#[derive(Default)]
struct QueueState {
    waiting: VecDeque<QueuedWork>,
    running: usize,
    /// Сколько из идущих держат окно.
    running_must_finish: usize,
}

/// Работа, взятая из очереди.
pub struct RunnableWork {
    id: Option<RequestId>,
    /// Имя места запроса.
    name: Option<&'static str>,
    queue: WorkQueue,
    must_finish: bool,
    run: RunFn,
}

/// Конец взятой работы; `None` в `outcome` - она запаниковала.
pub struct FinishedWork {
    id: Option<RequestId>,
    queue: WorkQueue,
    must_finish: bool,
    outcome: Option<WorkOutcome>,
}

impl RunnableWork {
    pub fn name(&self) -> Option<&'static str> {
        self.name
    }

    pub fn queue(&self) -> WorkQueue {
        self.queue
    }

    /// Исполняет работу; на любом потоке.
    pub fn run(self, system: &dyn System) -> FinishedWork {
        let RunnableWork {
            id,
            queue,
            must_finish,
            run,
            ..
        } = self;
        let run = std::panic::AssertUnwindSafe(|| run(system));
        let done = std::panic::catch_unwind(run).ok();

        FinishedWork {
            id,
            queue,
            must_finish,
            outcome: done,
        }
    }
}

/// Идёт ли другой запрос того же места в ту же очередь: у очереди, где начатому дают кончиться.
fn slot_is_running(table: &BTreeMap<RequestId, Request>, item: &QueuedWork) -> bool {
    let Some(request) = item.id.and_then(|id| table.get(&id)) else {
        return false;
    };
    let place = |it: &Request| (it.owner, it.queue, it.slot.clone());

    request.queue.newest_first()
        && request.slot.is_some()
        && table
            .values()
            .any(|it| it.is_running && place(it) == place(request))
}

/// Учёт работ, вопросов и подписок по владельцу.
pub(in crate::exec) struct Works {
    requests: BTreeMap<RequestId, Request>,
    open_questions: BTreeMap<QuestionId, OpenQuestion>,
    queues: BTreeMap<WorkQueue, QueueState>,
    subscriptions: BTreeMap<SubscriptionId, Weak<()>>,
    caches: AnswerCaches,
    background_sender: Sender<BackgroundMessage>,
}

impl Works {
    pub(in crate::exec) fn new(background_sender: Sender<BackgroundMessage>) -> Self {
        Works {
            requests: BTreeMap::new(),
            open_questions: BTreeMap::new(),
            queues: BTreeMap::new(),
            subscriptions: BTreeMap::new(),
            caches: AnswerCaches::default(),
            background_sender,
        }
    }

    /// Исполняет запросы компонентов; что из них сразу следует - в `steps`.
    pub(in crate::exec) fn apply(
        &mut self,
        op: WorkOp,
        system: &dyn System,
        steps: &mut Vec<Step>,
    ) {
        match op {
            WorkOp::Start {
                id,
                owner,
                query: start,
            } => self.begin(id, owner, start, system, steps),
            WorkOp::Notify {
                queue,
                invalidation,
                run,
            } => {
                if !self.accepts_work(queue) {
                    return;
                }
                self.caches.invalidate(queue, invalidation);
                let run = Box::new(move |system: &dyn System| {
                    run(system);

                    WorkOutcome::Sent
                });
                self.queues
                    .entry(queue)
                    .or_default()
                    .waiting
                    .push_back(QueuedWork {
                        id: None,
                        must_finish: false,
                        run,
                    });
            }
            WorkOp::Invalidate {
                queue,
                invalidation,
            } => self.caches.invalidate(queue, invalidation),
            WorkOp::Ask {
                id,
                question: asked,
            } => {
                self.cancel_slot(asked.owner, &asked.slot, |_| false, system, steps);
                self.open_questions.insert(id, asked);
            }
            WorkOp::AnswerWithQuery {
                question: ask,
                query: mut start,
            } => {
                if let Some(asked) = self.open_questions.remove(&ask) {
                    start.slot = Some(asked.slot);
                    self.begin(RequestId(ask.0), asked.owner, start, system, steps);
                }
            }
            WorkOp::Cancel { owner, slot } => {
                self.cancel_slot(owner, &slot, |_| false, system, steps);
            }
            WorkOp::Subscribe(open) => {
                if open.alive.strong_count() > 0 {
                    self.subscriptions.insert(open.id, open.alive);
                    (open.open)(system, self.background_sender.clone());
                }
            }
        }
    }

    /// Принимает ли очередь работу.
    fn accepts_work(&self, queue: WorkQueue) -> bool {
        match queue {
            WorkQueue::Process(ProcessQueue(server)) => self.subscriptions.contains_key(&server),
            _ => true,
        }
    }

    fn begin(
        &mut self,
        id: RequestId,
        owner: ComponentId,
        start: PreparedQuery,
        system: &dyn System,
        steps: &mut Vec<Step>,
    ) {
        let PreparedQuery {
            queue,
            needed: alive,
            slot,
            must_finish,
            indicator,
            begin,
            on_failure: lost,
        } = start;
        if let Some(slot) = &slot {
            let going = |it: &Request| it.is_running && it.queue == queue && queue.newest_first();
            self.cancel_slot(owner, slot, going, system, steps);
        }
        if !self.accepts_work(queue) {
            return steps.push(Step::Msg(lost()));
        }
        let (first, run) = begin(&mut self.caches, id, self.background_sender.clone(), system);
        steps.extend(first.map(|msg| Step::CachedAnswer { id, msg }));
        let request = Request {
            owner,
            _alive: alive,
            queue,
            slot,
            on_failure: lost,
            must_finish,
            indicator: indicator.map(|indicator| (indicator, system.now())),
            is_running: false,
            is_sent: false,
        };
        self.requests.insert(id, request);
        let item = QueuedWork {
            id: Some(id),
            must_finish,
            run,
        };
        let waiting = &mut self.queues.entry(queue).or_default().waiting;
        match queue.newest_first() {
            true => waiting.push_front(item),
            false => waiting.push_back(item),
        }
    }

    /// Освобождает место: запрос, кроме `but` и того, что должен дойти до конца, и вопрос, которые
    /// его держат, отменены.
    fn cancel_slot(
        &mut self,
        owner: ComponentId,
        slot: &RequestSlot,
        but: impl Fn(&Request) -> bool,
        system: &dyn System,
        steps: &mut Vec<Step>,
    ) {
        self.drop_requests(
            |it| it.owner == owner && it.slot.as_ref() == Some(slot) && !it.must_finish && !but(it),
            system,
        );
        let closed = self
            .open_questions
            .extract_if(.., |_, it| it.owner == owner && it.slot == *slot);
        steps.extend(closed.filter_map(|(id, it)| withdrawn_msg(it.service, id).map(Step::Msg)));
    }

    fn drop_requests(&mut self, dropped: impl Fn(&Request) -> bool, system: &dyn System) {
        for (id, request) in self.requests.extract_if(.., |_, it| dropped(it)) {
            if let WorkQueue::Process(ProcessQueue(server)) = request.queue
                && request.is_sent
            {
                system.cancel_request(server, id);
            }
        }
        let table = &self.requests;
        for queue in self.queues.values_mut() {
            queue
                .waiting
                .retain(|it| it.id.is_none_or(|id| table.contains_key(&id)));
        }
    }

    /// Владелец сброшен: его запросы, кроме тех, что должны дойти до конца, и вопросы отменены,
    /// вопросам к нему - `ServiceReset`.
    pub(in crate::exec) fn cancel_all_of(
        &mut self,
        component: ComponentId,
        system: &dyn System,
    ) -> Vec<Step> {
        self.drop_requests(|it| it.owner == component && !it.must_finish, system);
        let closed = self
            .open_questions
            .extract_if(.., |_, it| it.owner == component || it.service == component);

        closed
            .filter_map(|(id, it)| match it.owner == component {
                true => withdrawn_msg(it.service, id),
                false => Some(it.on_service_reset),
            })
            .map(Step::Msg)
            .collect()
    }

    /// Кончает подписки, чьё значение владелец выбросил; запросам в их очереди - отказ.
    pub(in crate::exec) fn close_dropped_subscriptions(
        &mut self,
        system: &dyn System,
        steps: &mut Vec<Step>,
    ) {
        let ended = self
            .subscriptions
            .extract_if(.., |_, alive| alive.strong_count() == 0);
        for (id, _) in ended.collect::<Vec<_>>() {
            let queue = WorkQueue::Process(ProcessQueue(id));
            self.queues.remove(&queue);
            self.caches.server.remove(&id);
            system.stop_subscription(id);
            let gone = self.requests.extract_if(.., |_, it| it.queue == queue);
            steps.extend(gone.map(|(_, it)| Step::Msg((it.on_failure)())));
        }
    }

    /// Ждёт ли вопрос ответа.
    pub(in crate::exec) fn is_question_open(&self, id: QuestionId) -> bool {
        self.open_questions.contains_key(&id)
    }

    /// Последний ответ дан; `false` - вопрос уже отменён.
    pub(in crate::exec) fn close_question(&mut self, id: QuestionId) -> bool {
        self.open_questions.remove(&id).is_some()
    }

    /// Не отменён ли запрос.
    pub(in crate::exec) fn is_request_active(&self, id: RequestId) -> bool {
        self.requests.contains_key(&id)
    }

    /// Следующие работы очередей в пределах их параллельности.
    pub(in crate::exec) fn take(&mut self) -> Vec<RunnableWork> {
        let (table, mut taken) = (&mut self.requests, Vec::new());
        for (&work_queue, queue) in &mut self.queues {
            while queue.running < work_queue.limit()
                && let Some(next) = queue
                    .waiting
                    .iter()
                    .position(|it| !slot_is_running(table, it))
                && let Some(QueuedWork {
                    id,
                    must_finish,
                    run,
                }) = queue.waiting.remove(next)
            {
                queue.running += 1;
                queue.running_must_finish += usize::from(must_finish);
                let mut request = id.and_then(|id| table.get_mut(&id));
                if let Some(request) = &mut request {
                    request.is_running = true;
                }
                taken.push(RunnableWork {
                    id,
                    name: request.and_then(|it| Some(it.slot.as_ref()?.name)),
                    queue: work_queue,
                    must_finish,
                    run,
                });
            }
        }

        taken
    }

    /// Значки работ по порядку; время каждого - с начала первой его работы.
    pub(in crate::exec) fn indicators(&self) -> Vec<(WorkIndicator, Instant)> {
        let mut indicators: Vec<(WorkIndicator, Instant)> = Vec::new();
        for (indicator, since) in self.requests.values().filter_map(|it| it.indicator) {
            if !indicators.iter().any(|(known, _)| *known == indicator) {
                indicators.push((indicator, since));
            }
        }

        indicators
    }

    /// Есть ли работы, до конца которых окно не закрывается.
    pub(in crate::exec) fn has_must_finish_work(&self) -> bool {
        let keeps = |queue: &QueueState| {
            queue.running_must_finish > 0 || queue.waiting.iter().any(|it| it.must_finish)
        };

        self.queues.values().any(keeps)
    }

    /// Конец работы: сообщение владельцу; у отменённой и у отправки - ничего.
    pub(in crate::exec) fn finish_work(
        &mut self,
        done: FinishedWork,
        system: &dyn System,
    ) -> Option<Msg> {
        if let Some(queue) = self.queues.get_mut(&done.queue) {
            queue.running -= 1;
            queue.running_must_finish -= usize::from(done.must_finish);
        }
        let id = done.id?;
        match done.outcome {
            Some(WorkOutcome::Answer(finish)) => {
                self.requests.remove(&id)?;

                finish(&mut self.caches)
            }
            Some(WorkOutcome::Sent) => {
                match (self.requests.get_mut(&id), done.queue) {
                    (Some(request), _) => request.is_sent = true,
                    (None, WorkQueue::Process(ProcessQueue(server))) => {
                        system.cancel_request(server, id)
                    }
                    (None, _) => {}
                }

                None
            }
            None => Some((self.requests.remove(&id)?.on_failure)()),
        }
    }

    /// Пришедшее само: сообщение владельцу; от конченой подписки и отменённому вопросу - ничего.
    pub(in crate::exec) fn accept_background(&mut self, arrival: BackgroundMessage) -> Option<Msg> {
        match arrival {
            BackgroundMessage::Item(id, msg) => self.subscriptions.contains_key(&id).then_some(msg),
            BackgroundMessage::Progress(id, msg) => self.requests.contains_key(&id).then_some(msg),
            BackgroundMessage::Reply(id, finish) => {
                self.requests.remove(&id)?;

                finish(&mut self.caches)
            }
        }
    }

    /// Открытые подписки.
    #[cfg(test)]
    pub(in crate::exec) fn subscriptions(&self) -> Vec<SubscriptionId> {
        self.subscriptions.keys().copied().collect()
    }
}
