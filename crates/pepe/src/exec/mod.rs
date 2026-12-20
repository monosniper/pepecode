//! Исполнитель: стек доставки, публикация, ввод, работа, кадр, паники.

mod ask;
mod component;
pub mod fuse;
pub mod input;
mod key;
mod publish;
mod stack;
mod tracked;
pub mod view;
pub mod work;

#[cfg(test)]
use std::collections::BTreeMap;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

pub use ask::{AskId, Asker, Reply, Service};
pub use component::{
    Action, Component, Cx, Due, Event, ExecEvent, Frames, Msg, Never, Part, WindowOp,
};
pub use key::{Family, Key, KeyRef, Many, One, Permits, Published, Reader, Seen, Stored, Value};
pub(crate) use tracked::feeds;
pub use tracked::{Publishes, Tracked, Unit, View};

use crate::world::World;
use component::{Delivery, Out, Parts, Step, Torn};
use input::{Cursor, Input, Mods, Pointing, Under};
use pepe_ui::draw::{Display, FontBase, Fonts, Raster};
use stack::StackState;
use view::{AreaRef, HotView, Point, Rect, WindowView};
use work::{Arrival, Finished, Taken, WorkOp, Works};

/// Шагов стека за одно событие; больше - круг сообщений.
pub(crate) const STEPS: usize = 100_000;

/// Столько паник за `SPAN` - череда: выход.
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
    Due,
    /// Подписка заказана, её значение ещё не в состоянии.
    Subscribed,
}

impl At {
    pub const ALL: &[At] = &[
        At::Handle,
        At::On,
        At::Changed,
        At::Input,
        At::Deadline,
        At::View,
        At::Under,
        At::Paint,
        At::Due,
        At::Subscribed,
    ];
}

/// Счётчики для сценариев.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct Counts {
    /// Пересчёты видов по экземплярам.
    pub views: BTreeMap<KeyRef, usize>,
    /// Доставки по компонентам.
    pub deliveries: BTreeMap<Part, usize>,
    /// Ввод в области по порядку.
    pub inputs: Vec<(AreaRef, Input)>,
}

/// Владелец области упал, отвечая на вопрос.
struct Fell;

pub struct Exec {
    world: Arc<dyn World>,
    fonts: Fonts,
    raster: Raster,
    parts: Parts,
    published: Published,
    readers: publish::Readers,
    stack: Vec<Step>,
    stack_state: StackState,
    pointing: Pointing,
    /// Просьбы к окну с прошлого `take_window`.
    asked: Vec<WindowOp>,
    works: Works,
    arrivals: mpsc::Receiver<Arrival>,
    now: Instant,
    /// Последний выданный номер запроса, вопроса, подписки.
    number: u64,
    /// Когда падали за `SPAN`.
    fallen: Vec<Instant>,
    /// Просили выйти: ввода нет, начатое доходит до конца.
    leaving: bool,
    /// Череда паник: стек не исполняется.
    exiting: bool,
    /// Версия опубликованного, по которой нарисован кадр; `None` - кадр не целый.
    painted: Option<u64>,
    /// В прошлом такте что-то ехало.
    was_gliding: bool,
    /// Когда нарисованное сменится само.
    frame_at: Option<Instant>,
    frame: Vec<(AreaRef, Display)>,
    frames: usize,
    #[cfg(test)]
    pub counts: Counts,
    /// Порядок получателей обратный.
    reversed: bool,
}

/// Запуск и внешние события.
impl Exec {
    pub fn new(world: Arc<dyn World>, root: PathBuf, window: WindowView, reversed: bool) -> Self {
        let (sender, arrivals) = mpsc::channel();
        let now = world.now();
        let mut published = Published::new();
        published.put(&KeyRef::Window(()), Some(Value::Window(window)));
        published.put(&KeyRef::Project(()), Some(Value::Project(root)));
        published.put(&KeyRef::Hot(()), Some(Value::Hot(HotView::default())));
        published.put(&KeyRef::Tip(()), Some(Value::Tip(None)));
        published.put(&KeyRef::Held(()), Some(Value::Held(Mods::NONE)));
        published.put(&KeyRef::Working(()), Some(Value::Working(Vec::new())));

        Exec {
            world,
            fonts: Fonts::new(),
            raster: Raster::default(),
            parts: Parts::default(),
            published,
            readers: Default::default(),
            stack: Vec::new(),
            stack_state: StackState::default(),
            pointing: Pointing::default(),
            asked: Vec::new(),
            works: Works::new(sender),
            arrivals,
            now,
            number: 0,
            fallen: Vec::new(),
            leaving: false,
            exiting: false,
            painted: None,
            was_gliding: false,
            frame_at: None,
            frame: Vec::new(),
            frames: 0,
            #[cfg(test)]
            counts: Counts::default(),
            reversed,
        }
    }

    /// Первый такт: начальное состояние опубликовано, наблюдатели видят всё как появление.
    pub fn start(&mut self) {
        self.begin();
        self.push(Step::Changed(vec![KeyRef::Window(()), KeyRef::Project(())]));
        self.publish(self.all(), Vec::new());
        self.finish();
    }

    /// Экземпляры всех компонентов.
    fn all(&self) -> Vec<KeyRef> {
        let mut keys = Vec::new();
        for &part in Part::ALL {
            self.parts.keys(part, &mut |key| keys.push(key));
        }

        keys
    }

    /// Окно другое: размер, масштаб, развёрнутость, фокус.
    pub fn window(&mut self, window: WindowView) {
        self.begin();
        self.publish([], vec![(KeyRef::Window(()), Value::Window(window))]);
        self.finish();
    }

    /// Пришли шрифты системы: у знаков, которых в своих нет, другая ширина.
    pub fn system_fonts(&mut self, base: &FontBase) {
        self.begin();
        self.fonts.system(base);
        self.painted = None;
        self.publish(self.all(), Vec::new());
        self.finish();
    }

    /// Открыт другой проект.
    pub fn project(&mut self, root: PathBuf) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.publish([], vec![(KeyRef::Project(()), Value::Project(root))]);
        self.finish();
    }

    /// Сообщение снаружи окна: командная строка, сеанс.
    pub fn send(&mut self, msg: impl Into<Msg>) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.push(Step::Msg(msg.into()));
        self.finish();
    }

    /// Итог взятой работы.
    pub fn done(&mut self, done: Finished) {
        self.begin();
        if let Some(msg) = self.works.finished(done, &*self.world) {
            self.push(Step::Msg(msg));
        }
        self.finish();
    }

    /// Одно пришедшее само - значение подписки или ответ процесса, если оно есть.
    pub fn arrive(&mut self) -> bool {
        let Ok(arrival) = self.arrivals.try_recv() else {
            return false;
        };
        self.begin();
        if let Some(msg) = self.works.arrived(arrival) {
            self.push(Step::Msg(msg));
        }
        self.finish();

        true
    }

    /// Пробуждение: наступившие сроки, кадр доезда.
    pub fn wake(&mut self) {
        self.begin();
        self.pull_beyond();
        for part in self.order() {
            if !self.exiting && self.due(part).is_some_and(|due| due.at <= self.now) {
                self.deliver(part, Delivery::Deadline);
                self.run();
            }
        }
        self.finish();
    }

    /// Когда проснуться; пока что-то едет - сразу.
    pub fn sleep_until(&mut self) -> Option<Instant> {
        self.sleep_but(None)
    }

    /// Когда проснуться, не считая сроков компонента `but`.
    pub fn sleep_but(&mut self, but: Option<Part>) -> Option<Instant> {
        let now = self.now;
        loop {
            let pointing = self.pointing.due();
            let parts = Part::ALL.iter().filter(|&&part| Some(part) != but);
            let due: Vec<Due> = parts.filter_map(|&part| self.due(part)).collect();
            let next = due
                .into_iter()
                .map(|due| match due.frames {
                    Frames::Until => now,
                    Frames::Once | Frames::No => due.at,
                })
                .chain(pointing)
                .min();
            if self.stack.is_empty() {
                return next;
            }
            self.finish();
        }
    }

    /// Упал код вне компонентов: правки - в каталог восстановления, череда паник - выход.
    pub fn stumbled(&mut self) {
        self.begin();
        self.rescue();
        if self.panicked() >= PANICS {
            return self.give_up();
        }
        self.push(Step::Event(Event::Exec(ExecEvent::Stumbled)));
    }

    /// Окна больше нет: правки - в каталог восстановления, выход.
    pub fn abandon(&mut self) {
        self.begin();
        self.rescue();
        self.give_up();
    }

    /// Просьбы к окну с прошлого раза.
    pub fn take_window(&mut self) -> Vec<WindowOp> {
        std::mem::take(&mut self.asked)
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
            fonts: &self.fonts,
        }
    }

    /// Нарисованное области в каждом её месте, снизу вверх.
    pub fn drawn(&self, area: &AreaRef) -> impl Iterator<Item = &Display> {
        let of = move |(it, _): &&(AreaRef, Display)| it == area;

        self.frame.iter().filter(of).map(|(_, list)| list)
    }

    /// Нарисованное по порядку, снизу вверх.
    pub fn frame(&self) -> impl Iterator<Item = &Display> {
        self.frame.iter().map(|(_, list)| list)
    }

    /// Сколько кадров нарисовано.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Едет ли что-то: нужен кадр за кадром.
    pub fn moving(&self) -> bool {
        self.was_gliding
    }

    /// Время последнего такта.
    pub fn now(&self) -> Instant {
        self.now
    }

    /// Кадр - в точки 0x00RRGGBB окна `size` поверх прежних: корень окна закрашивает каждую
    /// точку; кадр без него - по чистым.
    pub fn raster(&mut self, pixels: &mut [u32], size: (usize, usize)) {
        if self
            .frame
            .first()
            .is_none_or(|(area, _)| *area != view::ROOT)
        {
            pixels.fill(0);
        }
        let seen = Seen {
            published: &self.published,
            fonts: &self.fonts,
        };
        for (_, list) in &self.frame {
            (self.raster).draw(list, (seen.look(), &self.fonts), pixels, size);
        }
    }

    pub fn cursor(&self) -> Cursor {
        self.pointing.cursor
    }

    /// Окно закрыто: просили выйти или череда паник, и начатые записи кончились.
    pub fn closed(&self) -> bool {
        (self.leaving || self.exiting) && !self.works.keeping()
    }

    /// Выход - из-за череды паник.
    pub fn crashed(&self) -> bool {
        self.exiting
    }

    /// Берёт ли исполнитель ввод.
    fn takes_input(&self) -> bool {
        !self.leaving && !self.exiting
    }
}

/// Такт.
impl Exec {
    fn begin(&mut self) {
        self.now = self.world.now();
    }

    /// Тишина, перепроверка наведения, знаки работ, кадр; паника в них - сброс и кадр заново.
    fn finish(&mut self) {
        loop {
            self.run();
            self.hover();
            let signs = self.works.signs();
            self.publish([], vec![(KeyRef::Working(()), Value::Working(signs))]);
            self.run();
            let dues: Vec<Due> = Part::ALL
                .iter()
                .filter_map(|&part| self.due(part))
                .collect();
            let gliding = dues.iter().any(|due| due.frames == Frames::Until);
            // Первый такт после доезда показывает конечное место.
            let moved = std::mem::replace(&mut self.was_gliding, gliding) || gliding;
            let once = dues.iter().filter(|due| due.frames == Frames::Once);
            let next = once.map(|due| due.at).min();
            let came = std::mem::replace(&mut self.frame_at, next).is_some_and(|at| at <= self.now);
            if moved || came || self.painted != Some(self.published.last()) {
                self.paint();
            }
            if self.stack.is_empty() {
                return;
            }
        }
    }

    fn paint(&mut self) {
        self.painted = Some(self.published.last());
        self.frames += 1;
        self.fonts.next_frame();
        let layers = self
            .see::<view::Stack>(&())
            .map(|stack| stack::layers(&self.seen(), stack, self.now));
        let mut frame = Vec::new();
        for (area, rect) in layers.unwrap_or_default() {
            let mut list = Display::default();
            let paint = AssertUnwindSafe(|| {
                let at = (&area, rect);
                fuse::call(area.part, At::Paint, || {
                    self.parts.paint(at, self.now, &self.seen(), &mut list);
                });
            });
            match catch_unwind(paint) {
                Ok(()) => frame.push((area, list)),
                Err(_) => {
                    self.fall(area.part, Torn::default());
                    self.painted = None;
                }
            }
        }
        self.frame = frame;
    }

    /// Что под точкой области, `None` - точка мимо; паника - компонент сброшен, ввод отменён.
    fn under(&mut self, area: &AreaRef, at: Point) -> Result<Option<Under>, Fell> {
        let under = AssertUnwindSafe(|| {
            fuse::call(area.part, At::Under, || {
                self.parts.under(area, at, self.now, &self.seen())
            })
        });
        match catch_unwind(under) {
            Ok(under) => Ok(under),
            Err(_) => {
                self.fall(area.part, Torn::default());
                self.run();

                Err(Fell)
            }
        }
    }

    fn due(&mut self, part: Part) -> Option<Due> {
        let due = AssertUnwindSafe(|| {
            fuse::call(part, At::Due, || {
                self.parts.next_deadline(part, self.now, &self.seen())
            })
        });
        match catch_unwind(due) {
            Ok(due) => due,
            Err(_) => {
                self.fall(part, Torn::default());

                None
            }
        }
    }

    /// Шаг на стек; после череды паник стек пуст и пуст остаётся.
    fn push(&mut self, step: Step) {
        if !self.exiting {
            self.stack.push(step);
        }
    }

    fn order(&self) -> Vec<Part> {
        let mut parts = Part::ALL.to_vec();
        if self.reversed {
            parts.reverse();
        }

        parts
    }

    /// Стек до тишины. Круг сообщений - то, что выше наименьшей высоты стека за вторую половину
    /// предела: ниже неё он не опускался.
    fn run(&mut self) {
        let (mut steps, mut floor) = (0, usize::MAX);
        while let Some(step) = self.stack.pop() {
            steps += 1;
            if steps > STEPS / 2 {
                floor = floor.min(self.stack.len());
            }
            if steps > STEPS {
                let mut circle = self.stack.split_off(floor);
                circle.push(step);
                (steps, floor) = (0, usize::MAX);
                self.circled(circle);
                continue;
            }
            self.step(step);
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
            Step::Input(area, input) => {
                #[cfg(test)]
                self.counts.inputs.push((area.clone(), input.clone()));
                self.deliver(area.part, Delivery::Input(&area.area, input));
            }
            Step::Focus { area, pointer } => self.choose(&area, pointer),
            Step::Chosen { key, choice } => {
                let area = view::AreaId::Standing(key.clone());
                let part = key.0;
                self.deliver(part, Delivery::Input(&area, Input::Chosen { key, choice }));
            }
            Step::Act(act, source, at) => self.route(act, source, at),
            Step::Grab(part, grab) => self.grab(part, grab),
            Step::LetGo(part) => self.pointing.forget(part),
            Step::Window(op) => self.asked.push(op),
            Step::Copy(clip) => self.world.copy(clip),
            Step::Ask { id, msg } => {
                if self.works.asking(id) {
                    self.push(Step::Msg(msg));
                }
            }
            Step::Ready { id, msg } => {
                if self.works.wanted(id) {
                    self.push(Step::Msg(msg));
                }
            }
            Step::Updated { id, msg } => {
                if self.works.asking(id) {
                    self.push(Step::Msg(msg));
                }
            }
            Step::Answered { id, msg } => {
                if self.works.answered(id) {
                    self.push(Step::Msg(msg));
                }
            }
            Step::Exit => self.leaving = true,
            Step::Project(root) => {
                self.publish([], vec![(KeyRef::Project(()), Value::Project(root))]);
            }
        }
    }

    /// Доставка одному: после неё - работа, публикация, шаги.
    fn deliver(&mut self, part: Part, what: Delivery) {
        let mut out = Out::new(self.number);
        let keys = what.keys(part);
        if self.call(part, what, &mut out) {
            return self.commit(out);
        }
        self.number = out.next;
        let opens = out.opens();
        self.fall(part, Torn { keys, opens });
    }

    /// Рассылка: все получатели читают опубликованное на её начало.
    fn broadcast<'e>(&mut self, what: impl Fn() -> Delivery<'e>, to: impl Fn(Part) -> bool) {
        let (mut all, mut fallen) = (Out::new(self.number), Vec::new());
        for part in self.order().into_iter().filter(|&part| to(part)) {
            let mut out = Out::new(all.next);
            let whole = self.call(part, what(), &mut out);
            all.next = out.next;
            if !whole {
                let (keys, opens) = (what().keys(part), out.opens());
                fallen.push((part, Torn { keys, opens }));
                continue;
            }
            all.touched.append(&mut out.touched);
            all.works.append(&mut out.works);
            all.steps.append(&mut out.steps);
        }
        self.commit(all);
        for (part, torn) in fallen {
            self.fall(part, torn);
        }
    }

    /// Вызов доставки; `false` - паника.
    fn call(&mut self, part: Part, what: Delivery, out: &mut Out) -> bool {
        let point = what.point();
        #[cfg(test)]
        {
            *self.counts.deliveries.entry(part).or_default() += 1;
        }
        let seen = Seen {
            published: &self.published,
            fonts: &self.fonts,
        };
        let deliver = || self.parts.deliver(part, what, (self.now, seen), out);
        let deliver = AssertUnwindSafe(|| match point {
            Some(point) => fuse::call(part, point, deliver),
            None => deliver(),
        });

        catch_unwind(deliver).is_ok()
    }

    /// Заказанное - полосам сразу, затем публикация; сменившееся - наблюдателям, за ним шаги.
    fn commit(&mut self, out: Out) {
        self.number = out.next;
        self.order_works(out.works, out.steps);
        self.publish(out.touched, Vec::new());
    }

    /// Заказанное - полосам, шаги - на стек.
    fn order_works(&mut self, works: impl IntoIterator<Item = WorkOp>, mut steps: Vec<Step>) {
        for op in works {
            self.works.apply(op, &*self.world, &mut steps);
        }
        self.works.end_dropped(&*self.world, &mut steps);
        for step in steps.into_iter().rev() {
            self.push(step);
        }
    }

    /// Компонент упал: сброс и публикация всего его, правки в каталог восстановления; затем его
    /// запросы и вопросы сняты, подписки открыты по живым `Sub`, `changed` по живому и
    /// оборванному.
    fn fall(&mut self, part: Part, torn: Torn) {
        if self.exiting {
            return;
        }
        self.pointing.forget(part);
        let panics = self.panicked();
        let mut out = Out::new(self.number);
        let mut whole = panics <= PANICS && self.call(part, Delivery::Reset, &mut out);
        self.number = out.next;
        let below = self.stack.len();
        if whole {
            self.parts
                .keys(part, &mut |key| _ = out.touched.insert(key));
            out.touched.extend(self.published.of(part));
            self.publish(std::mem::take(&mut out.touched), Vec::new());
            whole = !self.exiting;
        }
        self.rescue();
        if panics >= PANICS || !whole {
            return self.give_up();
        }
        // Сменившееся при публикации наблюдатели получают раньше остального.
        let changed = self.stack.split_off(below);
        self.push(Step::Event(Event::Exec(ExecEvent::Failed(part))));
        for step in self.works.forget(part, &*self.world) {
            self.push(step);
        }
        self.catch_up(part, torn.keys);
        let opens = torn.opens.into_iter().map(WorkOp::Open);
        self.order_works(opens.chain(out.works), out.steps);
        self.stack.extend(changed);
    }

    /// `changed` компоненту по живым экземплярам и по `torn`.
    fn catch_up(&mut self, part: Part, torn: Vec<KeyRef>) {
        let mut keys = torn;
        for &family in Family::ALL {
            keys.extend(self.published.all(family));
        }
        keys.retain(|key| component::watches(part, key));
        keys.sort();
        keys.dedup();
        if !keys.is_empty() {
            self.push(Step::Catchup(part, keys));
        }
    }

    /// Круг сообщений брошен: счёт - как у паники, всем - `changed` по живому и по брошенному.
    fn circled(&mut self, circle: Vec<Step>) {
        self.rescue();
        if self.panicked() >= PANICS {
            return self.give_up();
        }
        self.push(Step::Event(Event::Exec(ExecEvent::Stumbled)));
        let keys = circle.into_iter().flat_map(|step| match step {
            Step::Changed(keys) | Step::Catchup(_, keys) => keys,
            _ => Vec::new(),
        });
        let torn: Vec<KeyRef> = keys.collect();
        for part in self.order().into_iter().rev() {
            self.catch_up(part, torn.clone());
        }
    }

    /// Которая это паника за `SPAN`, чьи бы они ни были.
    fn panicked(&mut self) -> usize {
        self.fallen.retain(|at| self.now - *at < SPAN);
        self.fallen.push(self.now);

        self.fallen.len()
    }

    /// Правленые тексты - в каталог восстановления, по последнему опубликованному.
    fn rescue(&self) {
        let Some(root) = self.see::<view::Project>(&()) else {
            return;
        };
        for text in crate::list::edited(&self.seen()) {
            self.world.rescue(root, text);
        }
    }

    /// Череда паник или упавший сброс: выход, стек не исполняется.
    fn give_up(&mut self) {
        self.stack.clear();
        self.exiting = true;
    }
}

/// Место области `area`.
pub fn place_of(exec: &Exec, area: &AreaRef) -> Option<Rect> {
    exec.seen().place(area).map(|(_, place)| place.at(exec.now))
}

#[cfg(test)]
impl Exec {
    /// Вкладки: файл и открытие, за которым вкладка следует.
    pub fn tabs(&self) -> Vec<(PathBuf, u64)> {
        self.parts.tabs()
    }

    /// Вкладки левой и правой панели по порядку.
    pub fn rows(&self) -> [Vec<PathBuf>; 2] {
        self.parts.rows()
    }

    /// Компонент упал в покое.
    pub fn fell(&mut self, part: Part) {
        self.begin();
        self.fall(part, Torn::default());
        self.finish();
    }

    /// Открытые у исполнителя подписки.
    pub fn subs(&self) -> Vec<work::SubId> {
        self.works.subs()
    }

    /// Ближайший срок компонентов и указателя, кадры доезда не в счёт: так шагает время обвязка
    /// main.
    pub fn next_due(&mut self) -> Option<Instant> {
        let pointing = self.pointing.due();
        let due: Vec<Due> = Part::ALL
            .iter()
            .filter_map(|&part| self.due(part))
            .collect();

        due.into_iter().map(|due| due.at).chain(pointing).min()
    }

    /// Каждый компонент ещё раз получает `changed` по всем живым экземплярам; `true` -
    /// опубликованное не сменилось.
    pub fn repeats(&mut self, parts: &[Part]) -> bool {
        let before = self.published.last();
        self.begin();
        for &part in parts {
            self.catch_up(part, Vec::new());
            self.run();
        }

        self.published.last() == before
    }
}
