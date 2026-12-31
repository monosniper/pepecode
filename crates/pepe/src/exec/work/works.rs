//! Учёт работ: очереди, начатые и конченые работы, вопросы и подписки компонентов.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Weak, mpsc::Sender},
    time::Instant,
};

use super::{
    AnswerCaches, BackgroundMessage, OpenQuestion, PreparedQuery, ProcessQueue, RequestSlot, RunFn,
    ShownQuery, SubscriptionId, WorkOp, WorkOutcome, WorkQueue,
};
use crate::{
    exec::{
        ComponentId, Msg,
        ask::QuestionId,
        component::{Step, withdrawn_msg},
        view::{WorkId, WorkView},
        work::RequestId,
    },
    system::System,
};
use pepe_ui::draw::parts::WorkLook;

struct Request {
    owner: ComponentId,
    /// `None` - работе сказано, что ответ не нужен.
    cancel_guard: Option<Arc<()>>,
    queue: WorkQueue,
    slot: Option<RequestSlot>,
    on_failure: Box<dyn FnOnce() -> Msg + Send>,
    must_finish: bool,
    stops_on_exit: bool,
    /// Подпись и с какого времени она показана.
    shown: Option<(ShownQuery, Instant)>,
    is_running: bool,
    is_sent: bool,
}

struct QueuedWork {
    /// Номер запроса; `None` - это уведомление процессу.
    id: Option<RequestId>,
    must_finish: bool,
    run: RunFn,
}

#[derive(Default)]
struct QueueState {
    waiting: VecDeque<QueuedWork>,
    running_count: usize,
    /// Сколько из них не дают окну закрыться.
    running_must_finish_count: usize,
}

pub struct RunnableWork {
    id: Option<RequestId>,
    name: Option<&'static str>,
    queue: WorkQueue,
    must_finish: bool,
    run: RunFn,
}

/// Итог взятой работы; в `outcome` `None`, если она запаниковала.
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

    /// Исполняет работу. Вызывать можно на любом потоке.
    pub fn run(self, system: &dyn System) -> FinishedWork {
        let RunnableWork {
            id,
            queue,
            must_finish,
            run,
            ..
        } = self;
        let run = std::panic::AssertUnwindSafe(|| run(system));
        let outcome = std::panic::catch_unwind(run).ok();

        FinishedWork {
            id,
            queue,
            must_finish,
            outcome,
        }
    }
}

/// Выполняется ли уже запрос того же места в той же очереди. Важно только для очередей, где новая
/// работа идёт первой: там начатую доводят до конца.
fn slot_is_running(requests: &BTreeMap<RequestId, Request>, work: &QueuedWork) -> bool {
    let Some(request) = work.id.and_then(|id| requests.get(&id)) else {
        return false;
    };
    let slot_key = |other: &Request| (other.owner, other.queue, other.slot.clone());

    request.queue.is_newest_first()
        && request.slot.is_some()
        && requests
            .values()
            .any(|other| other.is_running && slot_key(other) == slot_key(request))
}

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

    /// Исполняет просьбу компонента. Сообщения, которые из неё сразу следуют, кладёт в `steps`.
    pub(in crate::exec) fn apply(
        &mut self,
        op: WorkOp,
        system: &dyn System,
        steps: &mut Vec<Step>,
    ) {
        match op {
            WorkOp::Start { id, owner, query } => self.begin(id, owner, query, system, steps),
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
            WorkOp::Ask { id, question } => {
                self.cancel_slot(question.owner, &question.slot, |_| false, system, steps);
                self.open_questions.insert(id, *question);
            }
            WorkOp::AnswerWithQuery {
                question: question_id,
                mut query,
            } => {
                if let Some(question) = self.open_questions.remove(&question_id) {
                    query.slot = Some(question.slot);
                    self.begin(
                        RequestId(question_id.0),
                        question.owner,
                        query,
                        system,
                        steps,
                    );
                }
            }
            WorkOp::Cancel { owner, slot } => {
                self.cancel_slot(owner, &slot, |_| false, system, steps);
            }
            WorkOp::Show { owner, slot, shown } => {
                let requests = self.requests.values_mut();
                let of_slot =
                    requests.filter(|it| it.owner == owner && it.slot.as_ref() == Some(&slot));
                for request in of_slot {
                    let since = request
                        .shown
                        .map_or_else(|| system.now(), |(_, since)| since);
                    request.shown = Some((shown, since));
                }
            }
            WorkOp::Subscribe(new_subscription) => {
                if new_subscription.alive.strong_count() > 0 {
                    self.subscriptions
                        .insert(new_subscription.id, new_subscription.alive);
                    (new_subscription.open)(system, self.background_sender.clone());
                }
            }
        }
    }

    /// Очередь процесса принимает работу, только пока жива его подписка.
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
        query: PreparedQuery,
        system: &dyn System,
        steps: &mut Vec<Step>,
    ) {
        let PreparedQuery {
            queue,
            cancel_guard,
            slot,
            must_finish,
            stops_on_exit,
            shown,
            begin,
            on_failure,
        } = query;
        if let Some(slot) = &slot {
            let is_already_running =
                |it: &Request| it.is_running && it.queue == queue && queue.is_newest_first();
            self.cancel_slot(owner, slot, is_already_running, system, steps);
        }
        if !self.accepts_work(queue) {
            return steps.push(Step::Msg(on_failure()));
        }
        let (cached_msg, run) = begin(&mut self.caches, id, self.background_sender.clone(), system);
        steps.extend(cached_msg.map(|msg| Step::CachedAnswer { id, msg }));
        let request = Request {
            owner,
            cancel_guard: Some(cancel_guard),
            queue,
            slot,
            on_failure,
            must_finish,
            stops_on_exit,
            shown: shown.map(|shown| (shown, system.now())),
            is_running: false,
            is_sent: false,
        };
        self.requests.insert(id, request);
        let work = QueuedWork {
            id: Some(id),
            must_finish,
            run,
        };
        let waiting = &mut self.queues.entry(queue).or_default().waiting;
        match queue.is_newest_first() {
            true => waiting.push_front(work),
            false => waiting.push_back(work),
        }
    }

    /// Освобождает место `slot`: отменяет вопрос и запрос, которые его занимают, кроме запросов,
    /// для которых `is_kept`, и тех, что должны дойти до конца.
    fn cancel_slot(
        &mut self,
        owner: ComponentId,
        slot: &RequestSlot,
        is_kept: impl Fn(&Request) -> bool,
        system: &dyn System,
        steps: &mut Vec<Step>,
    ) {
        self.drop_requests(
            |it| {
                it.owner == owner
                    && it.slot.as_ref() == Some(slot)
                    && !it.must_finish
                    && !is_kept(it)
            },
            system,
        );
        let closed_questions = self
            .open_questions
            .extract_if(.., |_, it| it.owner == owner && it.slot == *slot);
        steps.extend(
            closed_questions.filter_map(|(id, it)| withdrawn_msg(it.service, id).map(Step::Msg)),
        );
    }

    fn drop_requests(&mut self, is_dropped: impl Fn(&Request) -> bool, system: &dyn System) {
        for (id, request) in self.requests.extract_if(.., |_, it| is_dropped(it)) {
            if let WorkQueue::Process(ProcessQueue(server)) = request.queue
                && request.is_sent
            {
                system.cancel_request(server, id);
            }
        }
        let requests = &self.requests;
        for queue_state in self.queues.values_mut() {
            queue_state
                .waiting
                .retain(|it| it.id.is_none_or(|id| requests.contains_key(&id)));
        }
    }

    /// Отменяет запросы и вопросы сброшенного компонента, кроме запросов, которые должны дойти до
    /// конца. Те, кто ждал ответа от него самого, получают `ServiceReset`.
    pub(in crate::exec) fn cancel_all_of(
        &mut self,
        component: ComponentId,
        system: &dyn System,
    ) -> Vec<Step> {
        self.drop_requests(|it| it.owner == component && !it.must_finish, system);
        let closed_questions = self
            .open_questions
            .extract_if(.., |_, it| it.owner == component || it.service == component);

        closed_questions
            .filter_map(|(id, it)| match it.owner == component {
                true => withdrawn_msg(it.service, id),
                false => Some(it.on_service_reset),
            })
            .map(Step::Msg)
            .collect()
    }

    /// Закрывает подписки, значение которых владелец выбросил. Запросы в их очередях получают
    /// отказ.
    pub(in crate::exec) fn close_dropped_subscriptions(
        &mut self,
        system: &dyn System,
        steps: &mut Vec<Step>,
    ) {
        let closed_subscriptions = self
            .subscriptions
            .extract_if(.., |_, alive| alive.strong_count() == 0);
        for (id, _) in closed_subscriptions.collect::<Vec<_>>() {
            let queue = WorkQueue::Process(ProcessQueue(id));
            self.queues.remove(&queue);
            self.caches.processes.remove(&id);
            system.stop_subscription(id);
            let failed_requests = self.requests.extract_if(.., |_, it| it.queue == queue);
            steps.extend(failed_requests.map(|(_, it)| Step::Msg((it.on_failure)())));
        }
    }

    pub(in crate::exec) fn is_question_open(&self, id: QuestionId) -> bool {
        self.open_questions.contains_key(&id)
    }

    /// Закрывает вопрос; `None` - он уже отменён.
    pub(in crate::exec) fn close_question(&mut self, id: QuestionId) -> Option<OpenQuestion> {
        self.open_questions.remove(&id)
    }

    pub(in crate::exec) fn is_request_active(&self, id: RequestId) -> bool {
        self.requests.contains_key(&id)
    }

    /// Берёт из очередей столько работ, сколько им можно выполнять одновременно.
    pub(in crate::exec) fn take(&mut self) -> Vec<RunnableWork> {
        let (requests, mut runnable) = (&mut self.requests, Vec::new());
        for (&queue, queue_state) in &mut self.queues {
            while queue_state.running_count < queue.limit()
                && let Some(index) = queue_state
                    .waiting
                    .iter()
                    .position(|it| !slot_is_running(requests, it))
                && let Some(QueuedWork {
                    id,
                    must_finish,
                    run,
                }) = queue_state.waiting.remove(index)
            {
                queue_state.running_count += 1;
                queue_state.running_must_finish_count += usize::from(must_finish);
                let mut request = id.and_then(|id| requests.get_mut(&id));
                if let Some(request) = &mut request {
                    request.is_running = true;
                }
                runnable.push(RunnableWork {
                    id,
                    name: request.and_then(|it| Some(it.slot.as_ref()?.name)),
                    queue,
                    must_finish,
                    run,
                });
            }
        }

        runnable
    }

    /// Идущие запросы, которые просили показать.
    pub(in crate::exec) fn shown_works(&self) -> Vec<WorkView> {
        let works = self.requests.iter().filter_map(|(id, request)| {
            let (ShownQuery { label, rank }, since) = request.shown?;

            Some(WorkView {
                id: WorkId {
                    component: request.owner,
                    number: id.0,
                },
                label,
                look: WorkLook::Ring,
                rank,
                since,
                percent: None,
                can_stop: false,
                steps: None,
            })
        });

        works.collect()
    }

    /// Окно закрывается: работам, которые из-за этого прекращаются, говорит, что ответ не нужен.
    pub(in crate::exec) fn stop_on_exit(&mut self) {
        for request in self.requests.values_mut().filter(|it| it.stops_on_exit) {
            request.cancel_guard = None;
        }
    }

    /// Есть ли работы, пока не кончатся которые, окно не закрывается.
    pub(in crate::exec) fn has_must_finish_work(&self) -> bool {
        let has_must_finish = |queue_state: &QueueState| {
            queue_state.running_must_finish_count > 0
                || queue_state.waiting.iter().any(|it| it.must_finish)
        };

        self.queues.values().any(has_must_finish)
    }

    /// Учитывает конец работы и возвращает сообщение владельцу. Его нет, если запрос отменён или
    /// работа только отправляла вопрос.
    pub(in crate::exec) fn finish_work(
        &mut self,
        finished: FinishedWork,
        system: &dyn System,
    ) -> Option<Msg> {
        if let Some(queue_state) = self.queues.get_mut(&finished.queue) {
            queue_state.running_count -= 1;
            queue_state.running_must_finish_count -= usize::from(finished.must_finish);
        }
        let id = finished.id?;
        match finished.outcome {
            Some(WorkOutcome::Answer(finish)) => {
                self.requests.remove(&id)?;

                finish(&mut self.caches)
            }
            Some(WorkOutcome::Sent) => {
                match (self.requests.get_mut(&id), finished.queue) {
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

    /// Возвращает сообщение владельцу о пришедшем. Его нет, если подписка закрыта или запрос
    /// отменён.
    pub(in crate::exec) fn accept_background(&mut self, message: BackgroundMessage) -> Option<Msg> {
        match message {
            BackgroundMessage::Item(id, msg) => self.subscriptions.contains_key(&id).then_some(msg),
            BackgroundMessage::Progress(id, msg) => self.requests.contains_key(&id).then_some(msg),
            BackgroundMessage::Reply(id, finish) => {
                self.requests.remove(&id)?;

                finish(&mut self.caches)
            }
        }
    }

    #[cfg(test)]
    pub(in crate::exec) fn subscriptions(&self) -> Vec<SubscriptionId> {
        self.subscriptions.keys().copied().collect()
    }
}
