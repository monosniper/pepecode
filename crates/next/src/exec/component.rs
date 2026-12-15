//! Компонент, его доставки и эффекты.

use std::{collections::BTreeSet, fmt::Debug, marker::PhantomData, sync::Arc, time::Instant};

use super::{
    ask::{AskId, Asker, Reply, Service},
    input::{Act, Input, Source, Under},
    key::{Family, KeyRef, Seen, Stored},
    tracked::Publishes,
    view::{AreaId, AreaRef, Point, StandingId},
    work::{Answer, CacheKey, Cached, Lane, Query, Slot, Start, Stream, Sub, WorkOp},
};
use crate::world::{Fonts, World};

/// Срок владельца.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Due {
    pub at: Instant,
    /// До срока что-то едет: нужны кадры.
    pub frames: bool,
    pub why: &'static str,
}

/// Список рисования: что и где.
pub type Display = Vec<(super::view::Rect, String)>;

pub trait Component: Publishes + Sized + 'static {
    const PART: Part;
    /// Семейства, за которыми следит.
    const WATCHES: &'static [Family];
    type Msg: Debug + Send + Into<Msg> + 'static;
    type Event: Debug + Into<Event> + 'static;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx<Self>);

    fn on(&mut self, _event: &Event, _cx: &mut Cx<Self>) {}

    /// Экземпляр сменился, появился или исчез.
    fn changed(&mut self, _key: &KeyRef, _cx: &mut Cx<Self>) {}

    fn input(&mut self, _area: &AreaId, _input: Input, _cx: &mut Cx<Self>) {}

    fn deadline(&mut self, _cx: &mut Cx<Self>) {}

    fn under(&self, _area: &AreaId, _at: Point, _now: Instant, _seen: &Seen) -> Under {
        Under::default()
    }

    fn paint(&self, _area: &AreaId, _now: Instant, _seen: &Seen, _out: &mut Display) {}

    fn next_deadline(&self) -> Option<Due> {
        None
    }

    fn reset_after_panic(&mut self, cx: &mut Cx<Self>);
}

/// Событий или сообщений у владельца нет.
#[derive(Debug)]
pub enum Never {}

impl From<Never> for Event {
    fn from(never: Never) -> Event {
        match never {}
    }
}

#[derive(Debug)]
pub enum ExecEvent {
    /// Действие пользователя: клавиша, нажатие, колесо.
    Acted,
    Failed(Part),
}

/// Шаг стека исполнителя.
pub(super) enum Step {
    Msg(Msg),
    Event(Event),
    /// Опубликованное сменилось: наблюдателям.
    Changed(Vec<KeyRef>),
    /// Все живые экземпляры - сброшенному.
    Catchup(Part, Vec<KeyRef>),
    Input(AreaRef, Input),
    Focus(AreaRef),
    /// Выбор в окошке стоящего вопроса - владельцу вопроса.
    Chosen {
        key: StandingId,
        choice: usize,
    },
    Act(Act, Source),
    Ask {
        id: AskId,
        owner: Part,
        service: Part,
        ask: Msg,
        gone: Msg,
    },
    Answered {
        id: AskId,
        msg: Msg,
    },
    Exit,
}

/// Что доставка сделала: тронутое, работа, шаги.
pub(super) struct Out {
    pub(super) touched: BTreeSet<KeyRef>,
    pub(super) works: Vec<WorkOp>,
    pub(super) steps: Vec<Step>,
    /// Следующий номер запроса, вопроса, подписки.
    pub(super) next: u64,
}

impl Out {
    pub(super) fn new(next: u64) -> Self {
        Out {
            touched: BTreeSet::new(),
            works: Vec::new(),
            steps: Vec::new(),
            next,
        }
    }

    fn number(&mut self) -> u64 {
        self.next += 1;

        self.next
    }
}

/// Чтение чужого и эффекты одной доставки компонента `C`.
pub struct Cx<'a, C> {
    pub now: Instant,
    seen: Seen<'a>,
    out: &'a mut Out,
    owner: PhantomData<fn(C)>,
}

impl<'a, C: Component> Cx<'a, C> {
    pub(super) fn new(now: Instant, seen: Seen<'a>, out: &'a mut Out) -> Self {
        Cx {
            now,
            seen,
            out,
            owner: PhantomData,
        }
    }

    pub(super) fn touch(&mut self, key: KeyRef) {
        self.out.touched.insert(key);
    }

    pub fn seen(&self) -> Seen<'a> {
        self.seen
    }

    pub fn see<K: Stored>(&self, id: &K::Id) -> Option<&'a K::Value> {
        self.seen.see::<K>(id)
    }

    pub fn ids<K: Stored>(&self) -> impl Iterator<Item = &'a K::Id> + use<'a, K, C> {
        self.seen.ids::<K>()
    }

    pub fn fonts(&self) -> &'a Fonts {
        self.seen.fonts()
    }

    pub fn to(&mut self, msg: impl Into<Msg>) {
        self.out.steps.push(Step::Msg(msg.into()));
    }

    pub fn emit(&mut self, event: C::Event) {
        self.out.steps.push(Step::Event(event.into()));
    }

    /// Клавиши - области `area`.
    pub fn focus(&mut self, area: AreaRef) {
        self.out.steps.push(Step::Focus(area));
    }

    /// Действие тем же путём, что клавиша: цепочке, затем дому.
    pub fn act(&mut self, act: Act, source: Source) {
        self.out.steps.push(Step::Act(act, source));
    }

    pub fn choose(&mut self, key: StandingId, choice: usize) {
        self.out.steps.push(Step::Chosen { key, choice });
    }

    pub fn exit(&mut self) {
        self.out.steps.push(Step::Exit);
    }

    /// Запрос без кэша: один ответ, `Fresh` или `Failed`.
    pub fn query<V: Send + 'static>(
        &mut self,
        query: Query<V>,
        reply: impl Fn(Answer<V>) -> C::Msg + Send + Sync + 'static,
    ) -> Slot {
        self.start(Start::plain(
            query,
            Arc::new(move |answer| reply(answer).into()),
        ))
    }

    /// Запрос с кэшем полосы: сохранённый ответ сразу, свежий - если он другой.
    pub fn query_cached<V: Cached>(
        &mut self,
        query: Query<V>,
        key: CacheKey,
        reply: impl Fn(Answer<V>) -> C::Msg + Send + Sync + 'static,
    ) -> Slot {
        self.start(Start::cached(
            query,
            key,
            Arc::new(move |answer| reply(answer).into()),
        ))
    }

    /// Уведомление полосе: идёт по порядку с запросами, ответа нет.
    pub fn tell(&mut self, lane: Lane, run: impl FnOnce(&dyn World) + Send + 'static) {
        self.start(Start::tell(lane, run));
    }

    fn start(&mut self, start: Start) -> Slot {
        let id = self.out.number();
        self.out.works.push(WorkOp::Start {
            id,
            owner: C::PART,
            start,
        });

        Slot(id)
    }

    /// Ответ запроса с местом `place` не нужен.
    pub fn cancel(&mut self, place: &'static str) {
        self.out.works.push(WorkOp::Cancel {
            owner: C::PART,
            place,
        });
    }

    pub fn subscribe<S: Stream>(
        &mut self,
        stream: S,
        item: impl Fn(S::Item) -> C::Msg + Send + Sync + 'static,
    ) -> Sub {
        let (sub, open) = Sub::open(self.out.number(), stream, move |it| item(it).into());
        self.out.works.push(WorkOp::Open {
            owner: C::PART,
            open,
        });

        sub
    }

    /// Вопрос службе `S`; ответ - сообщением `reply`.
    pub fn ask<S: Service>(
        &mut self,
        question: S::Question,
        reply: impl Fn(Reply<S::Reply>) -> C::Msg + Send + Sync + 'static,
    ) {
        let id = AskId(self.out.number());
        let gone = reply(Reply::Gone).into();
        let asker = Asker::new(id, C::PART, Arc::new(move |answer| reply(answer).into()));
        let ask = S::asked(question, asker).into();
        let (owner, service) = (C::PART, S::PART);
        self.out.steps.push(Step::Ask {
            id,
            owner,
            service,
            ask,
            gone,
        });
    }

    /// Последний ответ спросившему.
    pub fn answer(&mut self, asker: Asker<C>, reply: Reply<C::Reply>)
    where
        C: Service,
    {
        let (id, msg) = asker.answered(reply);
        self.out.steps.push(Step::Answered { id, msg });
    }
}

/// Что доставляется компоненту.
pub(super) enum Delivery<'e> {
    Msg(Msg),
    Event(&'e Event),
    Changed(&'e [KeyRef]),
    Input(&'e AreaId, Input),
    Deadline,
    Reset,
}

macro_rules! components {
    ($($name:ident: $field:ident = $path:path;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Part { $($name,)+ }

        impl Part {
            pub const ALL: &[Part] = &[$(Part::$name,)+];
        }

        #[derive(Debug)]
        pub enum Msg { $($name(<$path as Component>::Msg),)+ }

        impl Msg {
            pub(super) fn part(&self) -> Part {
                match self { $(Msg::$name(_) => Part::$name,)+ }
            }
        }

        $(impl From<<$path as Component>::Msg> for Msg {
            fn from(msg: <$path as Component>::Msg) -> Msg {
                Msg::$name(msg)
            }
        })+

        #[derive(Default)]
        pub(super) struct Parts { $($field: $path,)+ }

        impl Parts {
            pub(super) fn deliver(
                &mut self,
                part: Part,
                what: Delivery,
                (now, seen): (Instant, Seen),
                out: &mut Out,
            ) {
                match part {
                    $(Part::$name => {
                        let (it, cx) = (&mut self.$field, &mut Cx::new(now, seen, out));
                        match what {
                            Delivery::Msg(Msg::$name(msg)) => it.handle(msg, cx),
                            Delivery::Msg(msg) => unreachable!("{msg:?} не для {part:?}"),
                            Delivery::Event(event) => it.on(event, cx),
                            Delivery::Changed(keys) => {
                                for key in keys.iter().filter(|key| watches(part, key)) {
                                    it.changed(key, cx);
                                }
                            }
                            Delivery::Input(area, input) => it.input(area, input, cx),
                            Delivery::Deadline => it.deadline(cx),
                            Delivery::Reset => it.reset_after_panic(cx),
                        }
                    })+
                }
            }

            pub(super) fn under(&self, area: &AreaRef, at: Point, now: Instant, seen: &Seen) -> Under {
                match area.part {
                    $(Part::$name => self.$field.under(&area.area, at, now, seen),)+
                }
            }

            pub(super) fn paint(&self, area: &AreaRef, now: Instant, seen: &Seen, out: &mut Display) {
                match area.part {
                    $(Part::$name => self.$field.paint(&area.area, now, seen, out),)+
                }
            }

            pub(super) fn next_deadline(&self, part: Part) -> Option<Due> {
                match part { $(Part::$name => self.$field.next_deadline(),)+ }
            }

            pub(super) fn view(
                &self,
                part: Part,
                key: &KeyRef,
                seen: &mut super::key::Reader,
            ) -> Option<super::key::Value> {
                match part { $(Part::$name => self.$field.view(key, seen),)+ }
            }

            pub(super) fn keys(&self, part: Part, out: &mut dyn FnMut(KeyRef)) {
                match part { $(Part::$name => self.$field.keys(out),)+ }
            }
        }

        pub(super) fn watches(part: Part, key: &KeyRef) -> bool {
            let families = match part { $(Part::$name => <$path as Component>::WATCHES,)+ };

            families.contains(&key.family())
        }
    };
}

components! {
    Config: config = crate::config::Config;
    Layout: layout = crate::layout::Layout;
    Panes: panes = crate::panes::Panes;
    Texts: texts = crate::texts::Texts;
    Disk: disk = crate::disk::Disk;
    Servers: servers = crate::servers::Servers;
    Hints: hints = crate::hints::Hints;
    Search: search = crate::search::Search;
    Popup: popup = crate::popup::Popup;
    Guard: guard = crate::guard::Guard;
}

/// События всех владельцев.
#[derive(Debug)]
pub enum Event {
    Exec(ExecEvent),
    Texts(crate::texts::msg::TextsEvent),
    Disk(crate::disk::msg::DiskEvent),
}

impl From<crate::texts::msg::TextsEvent> for Event {
    fn from(event: crate::texts::msg::TextsEvent) -> Event {
        Event::Texts(event)
    }
}

impl From<crate::disk::msg::DiskEvent> for Event {
    fn from(event: crate::disk::msg::DiskEvent) -> Event {
        Event::Disk(event)
    }
}

/// Вопрос `id` к службе `part` снят; `None` - это не служба.
pub(super) fn withdrawn(part: Part, id: AskId) -> Option<Msg> {
    match part {
        Part::Popup => Some(crate::popup::Popup::withdrawn(id).into()),
        _ => None,
    }
}
