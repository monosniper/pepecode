//! Учёт работ: полосы, взятые и конченые работы, вопросы и подписки по хозяину.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Weak, mpsc::Sender},
    time::Instant,
};

use super::{Arrival, Asked, Caches, Done, Lane, Process, Run, Sign, Slot, Start, SubId, WorkOp};
use crate::{
    exec::{
        Msg, Part,
        ask::AskId,
        component::{Step, withdrawn},
        work::RequestId,
    },
    world::World,
};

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
pub(in crate::exec) struct Works {
    table: BTreeMap<RequestId, Request>,
    asks: BTreeMap<AskId, Asked>,
    lanes: BTreeMap<Lane, Queue>,
    subs: BTreeMap<SubId, Weak<()>>,
    caches: Caches,
    arrivals: Sender<Arrival>,
}

impl Works {
    pub(in crate::exec) fn new(arrivals: Sender<Arrival>) -> Self {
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
    pub(in crate::exec) fn apply(&mut self, op: WorkOp, world: &dyn World, steps: &mut Vec<Step>) {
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
    pub(in crate::exec) fn forget(&mut self, part: Part, world: &dyn World) -> Vec<Step> {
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
    pub(in crate::exec) fn end_dropped(&mut self, world: &dyn World, steps: &mut Vec<Step>) {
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
    pub(in crate::exec) fn asking(&self, id: AskId) -> bool {
        self.asks.contains_key(&id)
    }

    /// Последний ответ дан; `false` - вопрос уже снят.
    pub(in crate::exec) fn answered(&mut self, id: AskId) -> bool {
        self.asks.remove(&id).is_some()
    }

    /// Не отменён ли запрос.
    pub(in crate::exec) fn wanted(&self, id: RequestId) -> bool {
        self.table.contains_key(&id)
    }

    /// Следующие работы полос в пределах их параллельности.
    pub(in crate::exec) fn take(&mut self) -> Vec<Taken> {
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
    pub(in crate::exec) fn signs(&self) -> Vec<(Sign, Instant)> {
        let mut signs: Vec<(Sign, Instant)> = Vec::new();
        for (sign, since) in self.table.values().filter_map(|it| it.sign) {
            if !signs.iter().any(|(known, _)| *known == sign) {
                signs.push((sign, since));
            }
        }

        signs
    }

    /// Есть ли работы, до конца которых окно не закрывается.
    pub(in crate::exec) fn keeping(&self) -> bool {
        let keeps = |queue: &Queue| queue.kept > 0 || queue.waiting.iter().any(|it| it.keep);

        self.lanes.values().any(keeps)
    }

    /// Конец работы: сообщение хозяину; у отменённой и у отправки - ничего.
    pub(in crate::exec) fn finished(&mut self, done: Finished, world: &dyn World) -> Option<Msg> {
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
    pub(in crate::exec) fn arrived(&mut self, arrival: Arrival) -> Option<Msg> {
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
    pub(in crate::exec) fn subs(&self) -> Vec<SubId> {
        self.subs.keys().copied().collect()
    }
}
