//! Исполнитель: стек доставки, публикация, ввод, работа, кадр, паники.

mod ask;
mod component;
pub mod input;
mod key;
mod publish;
mod stack;
mod tracked;
pub mod view;
pub mod work;

use std::{
    collections::BTreeMap,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

pub use ask::{AskId, Asker, Reply, Service};
pub use component::{Component, Cx, Display, Due, Event, ExecEvent, Msg, Never, Part};
pub use key::{Family, Key, KeyRef, Many, One, Permits, Published, Reader, Seen, Stored, Value};
pub(crate) use tracked::feeds;
pub use tracked::{Publishes, Tracked, Unit, View};

use crate::world::World;
use ask::AskId as Id;
use component::{Delivery, Out, Parts, Step};
use input::{Cursor, Input, Pointing, Under};
use stack::StackState;
use view::{AreaRef, Point, Rect, WindowView};
use work::{Arrival, Finished, Taken, Works};

/// Шагов стека за одно событие; больше - круг сообщений.
const STEPS: usize = 100_000;

/// Столько паник одного компонента за `SPAN` - череда: выход.
const PANICS: usize = 3;
const SPAN: Duration = Duration::from_secs(10);

/// Вызов кода компонента.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    Handle,
    On,
    Changed,
    Input,
    Deadline,
    View,
    Under,
    Paint,
}

/// Счётчики для сценариев.
#[derive(Debug, Default)]
pub struct Counts {
    /// Пересчёты видов по экземплярам.
    pub views: BTreeMap<KeyRef, usize>,
    /// Доставки по компонентам.
    pub deliveries: BTreeMap<Part, usize>,
}

/// Вопрос службе: кто спросил, кто отвечает, отказ спросившему.
struct Asked {
    owner: Part,
    service: Part,
    gone: Msg,
}

pub struct Exec {
    world: Arc<dyn World>,
    parts: Parts,
    published: Published,
    readers: publish::Readers,
    stack: Vec<Step>,
    stack_state: StackState,
    pointing: Pointing,
    works: Works,
    asks: BTreeMap<Id, Asked>,
    arrivals: mpsc::Receiver<Arrival>,
    now: Instant,
    /// Последний выданный номер запроса, вопроса, подписки.
    number: u64,
    fallen: Vec<(Instant, Part)>,
    exiting: bool,
    /// Версия опубликованного, по которой нарисован кадр.
    painted: u64,
    frame: Vec<(AreaRef, Display)>,
    pub counts: Counts,
    /// Порядок получателей обратный.
    reversed: bool,
    /// Паника в следующем таком вызове.
    pub bomb: Option<(Part, At)>,
}

/// Запуск и внешние события.
impl Exec {
    pub fn new(world: Arc<dyn World>, root: PathBuf, size: (f64, f64), reversed: bool) -> Self {
        let (sender, arrivals) = mpsc::channel();
        let now = world.now();
        let (width, height) = size;
        let mut published = Published::new();
        published.put(
            &KeyRef::Window(()),
            Some(Value::Window(WindowView { width, height })),
        );
        published.put(&KeyRef::Project(()), Some(Value::Project(root)));

        Exec {
            world,
            parts: Parts::default(),
            published,
            readers: Default::default(),
            stack: Vec::new(),
            stack_state: StackState::default(),
            pointing: Pointing::default(),
            works: Works::new(sender),
            asks: BTreeMap::new(),
            arrivals,
            now,
            number: 0,
            fallen: Vec::new(),
            exiting: false,
            painted: 0,
            frame: Vec::new(),
            counts: Counts::default(),
            reversed,
            bomb: None,
        }
    }

    /// Первый такт: начальное состояние опубликовано, наблюдатели видят всё как появление.
    pub fn start(&mut self) {
        self.begin();
        let mut keys = Vec::new();
        for &part in Part::ALL {
            self.parts.keys(part, &mut |key| keys.push(key));
        }
        self.push(Step::Changed(vec![KeyRef::Window(()), KeyRef::Project(())]));
        self.publish(keys, Vec::new());
        self.finish();
    }

    pub fn resize(&mut self, width: f64, height: f64) {
        self.begin();
        let window = (
            KeyRef::Window(()),
            Value::Window(WindowView { width, height }),
        );
        self.publish([], vec![window]);
        self.finish();
    }

    /// Сообщение снаружи окна: командная строка, сеанс.
    pub fn send(&mut self, msg: impl Into<Msg>) {
        self.begin();
        self.push(Step::Msg(msg.into()));
        self.finish();
    }

    /// Итог взятой работы.
    pub fn done(&mut self, done: Finished) {
        self.begin();
        if let Some(msg) = self.works.finished(done) {
            self.push(Step::Msg(msg));
        }
        self.finish();
    }

    /// Одно значение подписок, если пришло.
    pub fn arrive(&mut self) -> bool {
        let Ok((id, msg)) = self.arrivals.try_recv() else {
            return false;
        };
        self.begin();
        if self.works.subscribed(id) {
            self.push(Step::Msg(msg));
        }
        self.finish();

        true
    }

    /// Пробуждение: наступившие сроки, кадр доезда.
    pub fn wake(&mut self) {
        self.begin();
        for part in self.order() {
            if self.due(part).is_some_and(|due| due.at <= self.now) {
                self.deliver(part, Delivery::Deadline);
                self.run();
            }
        }
        self.finish();
    }

    /// Когда проснуться; пока что-то едет - сразу.
    pub fn sleep_until(&mut self) -> Option<Instant> {
        let due: Vec<Due> = Part::ALL
            .iter()
            .filter_map(|&part| self.due(part))
            .collect();

        due.into_iter()
            .map(|due| if due.frames { self.now } else { due.at })
            .min()
    }

    /// Работы, которые полосы готовы отдать.
    pub fn take_works(&mut self) -> Vec<Taken> {
        self.works.take()
    }
}

/// Чтение снаружи: только опубликованное и нарисованное.
impl Exec {
    pub fn see<K: Stored>(&self, id: &K::Id) -> Option<&K::Value> {
        self.seen().see::<K>(id)
    }

    pub fn seen(&self) -> Seen<'_> {
        Seen {
            published: &self.published,
            fonts: self.world.fonts(),
        }
    }

    /// Нарисованное области.
    pub fn drawn(&self, area: &AreaRef) -> Option<&Display> {
        self.frame
            .iter()
            .find(|(it, _)| it == area)
            .map(|(_, list)| list)
    }

    pub fn cursor(&self) -> Cursor {
        self.pointing.cursor
    }

    pub fn exiting(&self) -> bool {
        self.exiting
    }
}

/// Такт.
impl Exec {
    fn begin(&mut self) {
        self.now = self.world.now();
    }

    /// Тишина, перепроверка наведения, кадр.
    fn finish(&mut self) {
        self.run();
        self.hover();
        let gliding = Part::ALL.to_vec().into_iter();
        let gliding = gliding
            .filter_map(|part| self.due(part))
            .any(|due| due.frames);
        if gliding || self.published.last() != self.painted {
            self.paint();
        }
        // Паника в рисовании: сброс доставлен до следующего события, кадр с областью - следом.
        if !self.stack.is_empty() {
            self.run();
            self.paint();
            self.run();
        }
    }

    fn paint(&mut self) {
        self.painted = self.published.last();
        let areas = self
            .see::<view::Stack>(&())
            .map(|stack| stack.order.clone());
        let mut frame = Vec::new();
        for area in areas.unwrap_or_default().into_iter().rev() {
            let armed = self.armed(area.part, At::Paint);
            let mut list = Vec::new();
            let paint = AssertUnwindSafe(|| {
                blow(armed);
                self.parts.paint(&area, self.now, &self.seen(), &mut list);
            });
            match catch_unwind(paint) {
                Ok(()) => frame.push((area, list)),
                Err(_) => self.fall(area.part),
            }
        }
        self.frame = frame;
    }

    /// Что под точкой области; паника - компонент сброшен, ввод отменён.
    fn under(&mut self, area: &AreaRef, at: Point) -> Option<Under> {
        let armed = self.armed(area.part, At::Under);
        let under = AssertUnwindSafe(|| {
            blow(armed);

            self.parts.under(area, at, self.now, &self.seen())
        });
        match catch_unwind(under) {
            Ok(under) => Some(under),
            Err(_) => {
                self.fall(area.part);

                None
            }
        }
    }

    fn due(&mut self, part: Part) -> Option<Due> {
        let due = AssertUnwindSafe(|| self.parts.next_deadline(part));
        match catch_unwind(due) {
            Ok(due) => due,
            Err(_) => {
                self.fall(part);

                None
            }
        }
    }

    fn push(&mut self, step: Step) {
        self.stack.push(step);
    }

    fn order(&self) -> Vec<Part> {
        let mut parts = Part::ALL.to_vec();
        if self.reversed {
            parts.reverse();
        }

        parts
    }

    /// Стек до тишины.
    fn run(&mut self) {
        let mut steps = 0;
        while let Some(step) = self.stack.pop() {
            steps += 1;
            assert!(
                steps < STEPS,
                "больше {STEPS} шагов за событие: круг сообщений"
            );
            if !self.exiting {
                self.step(step);
            }
        }
    }

    fn step(&mut self, step: Step) {
        match step {
            Step::Msg(msg) => self.deliver(msg.part(), Delivery::Msg(msg)),
            Step::Event(event) => self.broadcast(|| Delivery::Event(&event), |_| true),
            Step::Changed(keys) => {
                let watched = |part| keys.iter().any(|key| component::watches(part, key));
                self.broadcast(|| Delivery::Changed(&keys), watched);
            }
            Step::Catchup(part, keys) => self.deliver(part, Delivery::Changed(&keys)),
            Step::Input(area, input) => self.deliver(area.part, Delivery::Input(&area.area, input)),
            Step::Focus(area) => self.choose(&area),
            Step::Chosen { key, choice } => {
                let area = view::AreaId::Standing(key.clone());
                let part = key.0;
                self.deliver(part, Delivery::Input(&area, Input::Chosen { key, choice }));
            }
            Step::Act(act, source) => self.route(act, source),
            Step::Ask {
                id,
                owner,
                service,
                ask,
                gone,
            } => {
                self.asks.insert(
                    id,
                    Asked {
                        owner,
                        service,
                        gone,
                    },
                );
                self.push(Step::Msg(ask));
            }
            Step::Answered { id, msg } => {
                if self.asks.remove(&id).is_some() {
                    self.push(Step::Msg(msg));
                }
            }
            Step::Exit => self.exiting = true,
        }
    }

    /// Доставка одному: после неё - работа, публикация, шаги.
    fn deliver(&mut self, part: Part, what: Delivery) {
        let mut out = Out::new(self.number);
        let fell = !self.call(part, what, &mut out);
        self.commit(if fell { Out::new(out.next) } else { out });
        if fell {
            self.fall(part);
        }
    }

    /// Рассылка: все получатели читают опубликованное на её начало.
    fn broadcast<'e>(&mut self, what: impl Fn() -> Delivery<'e>, to: impl Fn(Part) -> bool) {
        let (mut all, mut fallen) = (Out::new(self.number), Vec::new());
        for part in self.order().into_iter().filter(|&part| to(part)) {
            let mut out = Out::new(all.next);
            let fell = !self.call(part, what(), &mut out);
            all.next = out.next;
            if fell {
                fallen.push(part);
                continue;
            }
            all.touched.append(&mut out.touched);
            all.works.append(&mut out.works);
            all.steps.append(&mut out.steps);
        }
        self.commit(all);
        for part in fallen {
            self.fall(part);
        }
    }

    /// Вызов доставки; `false` - паника.
    fn call(&mut self, part: Part, what: Delivery, out: &mut Out) -> bool {
        let point = match what {
            Delivery::Msg(_) => At::Handle,
            Delivery::Event(_) => At::On,
            Delivery::Changed(_) => At::Changed,
            Delivery::Input(..) => At::Input,
            Delivery::Deadline | Delivery::Reset => At::Deadline,
        };
        let armed = !matches!(what, Delivery::Reset) && self.armed(part, point);
        *self.counts.deliveries.entry(part).or_default() += 1;
        let seen = Seen {
            published: &self.published,
            fonts: self.world.fonts(),
        };
        let deliver = AssertUnwindSafe(|| {
            self.parts.deliver(part, what, (self.now, seen), out);
            // Состояние уже сменилось, эффекты пропадут.
            blow(armed);
        });

        catch_unwind(deliver).is_ok()
    }

    /// Работы - полосам сразу, затем публикация; сменившееся - наблюдателям, за ним шаги.
    fn commit(&mut self, out: Out) {
        self.number = out.next;
        let mut steps = out.steps;
        let ready: Vec<Msg> = out
            .works
            .into_iter()
            .filter_map(|op| self.works.apply(op, &*self.world))
            .collect();
        steps.extend(ready.into_iter().map(Step::Msg));
        steps.extend(
            self.works
                .end_dropped(&*self.world)
                .into_iter()
                .map(Step::Msg),
        );
        self.stack.extend(steps.into_iter().rev());
        self.publish(out.touched, Vec::new());
    }
}

/// Паники.
impl Exec {
    fn armed(&mut self, part: Part, point: At) -> bool {
        self.bomb.take_if(|bomb| *bomb == (part, point)).is_some()
    }

    /// Компонент упал: сброс, отмена его работ и вопросов, всё опубликованное заново.
    fn fall(&mut self, part: Part) {
        self.fallen.retain(|(at, _)| self.now - *at < SPAN);
        self.fallen.push((self.now, part));
        let times = self.fallen.iter().filter(|(_, it)| *it == part).count();
        let mut out = Out::new(self.number);
        if times >= PANICS || !self.call(part, Delivery::Reset, &mut out) {
            // ponytail: череда - только выход; аварийное сохранение - с переносом в pepe.
            self.exiting = true;
            return;
        }
        self.works.forget(part);
        self.push(Step::Event(Event::Exec(ExecEvent::Failed(part))));
        self.close_asks(part);
        let live = |family| self.published.all(family);
        let keys: Vec<KeyRef> = Family::ALL
            .iter()
            .flat_map(|&family| live(family))
            .collect();
        self.push(Step::Catchup(part, keys));
        self.parts
            .keys(part, &mut |key| _ = out.touched.insert(key));
        out.touched.extend(self.published.of(part));
        self.commit(out);
    }

    /// Вопросы упавшего сняты, вопросам к нему - `Gone`.
    fn close_asks(&mut self, part: Part) {
        let closed: Vec<(Id, Asked)> = self
            .asks
            .extract_if(.., |_, it| it.owner == part || it.service == part)
            .collect();
        for (id, asked) in closed {
            let msg = match asked.owner == part {
                true => component::withdrawn(asked.service, id),
                false => Some(asked.gone),
            };
            self.stack.extend(msg.map(Step::Msg));
        }
    }
}

fn blow(armed: bool) {
    assert!(!armed, "паника сценария");
}

/// Место области `area`.
pub fn place_of(exec: &Exec, area: &AreaRef) -> Option<Rect> {
    exec.seen().place(area).copied()
}
