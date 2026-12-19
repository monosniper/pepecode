//! Компонент, его доставки и эффекты.

use std::{collections::BTreeSet, fmt::Debug, marker::PhantomData, sync::Arc, time::Instant};

use super::{
    At,
    ask::{AskId, Asker, Reply, Service},
    fuse,
    input::{Act, Grab, Input, ResizeDirection, Source, Under},
    key::{Family, KeyRef, Seen, Stored},
    tracked::Publishes,
    view::{AreaId, AreaRef, Point, Rect, StandingId},
    work::{
        Answer, Asked, Lane, Opening, Query, RequestId, Slot, Start, StepTo, Stream, Sub, Touch,
        WorkOp,
    },
};
use crate::world::{Clip, Pasted, World};
use pepe_ui::{
    draw::{Display, Fonts, Look},
    text::{Text, t},
};

/// Срок владельца.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Due {
    pub at: Instant,
    pub frames: Frames,
    pub why: &'static str,
}

/// Кадры, которых хочет срок.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Frames {
    /// К сроку нужна доставка `deadline`.
    No,
    /// Один кадр в срок: нарисованное к нему сменится само.
    Once,
    /// Кадры всё время до срока и один после: нарисованное едет.
    Until,
}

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

    /// Что под точкой места области; `None` - точка мимо неё, ищется ниже.
    fn under(&self, _area: &AreaId, _at: Point, _now: Instant, _seen: &Seen) -> Option<Under> {
        Some(Under::default())
    }

    /// Нарисованное области в месте `rect` окна; у области с несколькими местами - по разу на
    /// каждое. Обрезает по `rect` сам владелец: тень окошка выходит за его место.
    fn paint(
        &self,
        _area: &AreaId,
        _rect: Rect,
        _now: Instant,
        _look: &Look,
        _seen: &Seen,
        _out: &mut Display,
    ) {
    }

    /// Ближайший срок; кадры до срока важнее ближнего срока без них.
    fn next_deadline(&self, _now: Instant, _seen: &Seen) -> Option<Due> {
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Key,
    Press,
    Wheel,
}

#[derive(Debug)]
pub enum ExecEvent {
    /// Действие пользователя.
    Acted(Action),
    /// Действия не сделать: почему.
    Refused(Text),
    Failed(Part),
    /// Упал код вне компонентов, или сообщения пошли по кругу.
    Stumbled,
}

/// Просьба к окну.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowOp {
    /// Окно идёт за указателем, пока кнопка зажата.
    DragMove,
    /// Край окна идёт за указателем.
    DragResize(ResizeDirection),
    Minimize,
    /// Развернуть или вернуть прежний размер.
    ToggleMaximize,
}

/// Шаг стека исполнителя.
pub(super) enum Step {
    Msg(Msg),
    Event(Event),
    /// Опубликованное сменилось: наблюдателям.
    Changed(Vec<KeyRef>),
    /// Живые экземпляры и экземпляры оборванной доставки - сброшенному.
    Catchup(Part, Vec<KeyRef>),
    Input(AreaRef, Input),
    Focus {
        area: AreaRef,
        pointer: bool,
    },
    /// Выбор в окошке стоящего вопроса - владельцу вопроса.
    Chosen {
        key: StandingId,
        choice: usize,
    },
    Act(Act, Source, AreaRef),
    /// Нажатая область компонента захватывает указатель.
    Grab(Part, Grab),
    /// Компоненту захваченный указатель не нужен.
    LetGo(Part),
    Window(WindowOp),
    /// Текст - в буфер обмена.
    Copy(Clip),
    /// Вопрос службе; снятый до доставки - не доставляется.
    Ask {
        id: AskId,
        msg: Msg,
    },
    /// Сохранённый ответ; отменённому запросу - не доставляется.
    Ready {
        id: RequestId,
        msg: Msg,
    },
    /// Не последний ответ спросившему.
    Updated {
        id: AskId,
        msg: Msg,
    },
    Answered {
        id: AskId,
        msg: Msg,
    },
    Exit,
    /// Открыт другой проект.
    Project(std::path::PathBuf),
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

    /// Заказанные подписки; остальное заказанное выброшено.
    pub(super) fn opens(self) -> Vec<Opening> {
        let opens = self.works.into_iter().filter_map(|op| match op {
            WorkOp::Open(open) => Some(open),
            _ => None,
        });

        opens.collect()
    }

    fn number(&mut self) -> u64 {
        self.next += 1;

        self.next
    }
}

/// Что осталось от оборванной доставки.
#[derive(Default)]
pub(super) struct Torn {
    /// Экземпляры, о которых она говорила.
    pub(super) keys: Vec<KeyRef>,
    /// Заказанные в ней подписки.
    pub(super) opens: Vec<Opening>,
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

    /// Цвета, размеры и подписи клавиш.
    pub fn look(&self) -> &'a Look {
        self.seen.look()
    }

    pub fn to(&mut self, msg: impl Into<Msg>) {
        fuse::tick();
        self.out.steps.push(Step::Msg(msg.into()));
    }

    pub fn emit(&mut self, event: C::Event) {
        fuse::tick();
        self.out.steps.push(Step::Event(event.into()));
    }

    /// Клавиши - области `area`; у строки, которая их взяла, просьба их не отнимает.
    pub fn focus(&mut self, area: AreaRef) {
        fuse::tick();
        let pointer = false;
        self.out.steps.push(Step::Focus { area, pointer });
    }

    /// Действие - области `at` или её предку, затем дому.
    pub fn act(&mut self, act: Act, source: Source, at: AreaRef) {
        fuse::tick();
        self.out.steps.push(Step::Act(act, source, at));
    }

    /// Нажатая область захватывает указатель до отпускания: зовётся в доставке нажатия.
    pub fn grab(&mut self, grab: Grab) {
        fuse::tick();
        self.out.steps.push(Step::Grab(C::PART, grab));
    }

    /// Захваченный указатель больше не нужен: шагов протяжки и отпускания не будет.
    pub fn let_go(&mut self) {
        fuse::tick();
        self.out.steps.push(Step::LetGo(C::PART));
    }

    pub fn window(&mut self, op: WindowOp) {
        fuse::tick();
        self.out.steps.push(Step::Window(op));
    }

    /// Текст - в буфер обмена: его ждать не надо, а прежнее чтение буфера запись не обгонит.
    pub fn copy(&mut self, clip: impl Into<Clip>) {
        fuse::tick();
        self.out.steps.push(Step::Copy(clip.into()));
    }

    /// Чтение буфера обмена: несколько идут по порядку просьб, копия за ними их не меняет.
    pub fn paste(&mut self, reply: impl Fn(Pasted) -> C::Msg + Send + Sync + 'static) {
        self.query(Query::paste(), move |answer| {
            reply(match answer {
                Answer::Fresh(pasted) | Answer::Cached(pasted) => pasted,
                Answer::Failed => Err(t(Text::ClipboardStopped).into()),
            })
        });
    }

    /// Действия не сделать: причина - пользователю.
    pub fn refuse(&mut self, why: Text) {
        fuse::tick();
        self.out
            .steps
            .push(Step::Event(Event::Exec(ExecEvent::Refused(why))));
    }

    pub fn choose(&mut self, key: StandingId, choice: usize) {
        fuse::tick();
        self.out.steps.push(Step::Chosen { key, choice });
    }

    /// Окно закрывается: ввода нет, начатое доходит до конца.
    pub fn exit(&mut self) {
        fuse::tick();
        self.out.steps.push(Step::Exit);
    }

    /// Открыт проект `root`: корень публикует исполнитель, просит один `Session`, когда `Guard`
    /// согласился.
    pub fn project(&mut self, root: std::path::PathBuf) {
        fuse::tick();
        self.out.steps.push(Step::Project(root));
    }

    /// Запрос полосе: сохранённый ответ, если полоса его помнит, затем свежий или отказ.
    pub fn query<V: Send + 'static>(
        &mut self,
        query: Query<V>,
        reply: impl Fn(Answer<V>) -> C::Msg + Send + Sync + 'static,
    ) {
        fuse::tick();
        let reply = Arc::new(move |answer| reply(answer).into());
        let (id, owner) = (RequestId(self.out.number()), C::PART);
        let start = Start::new(query, reply);
        self.out.works.push(WorkOp::Start { id, owner, start });
    }

    /// Запрос работы с ходом (`Query::stepped`): номера шагов - сообщениями `step` до ответа.
    pub fn query_stepped<V: Send + 'static>(
        &mut self,
        query: Query<V>,
        step: impl Fn(usize) -> C::Msg + Send + Sync + 'static,
        reply: impl Fn(Answer<V>) -> C::Msg + Send + Sync + 'static,
    ) {
        fuse::tick();
        let reply = Arc::new(move |answer| reply(answer).into());
        let step: StepTo = Arc::new(move |number| step(number).into());
        let (id, owner) = (RequestId(self.out.number()), C::PART);
        let start = Start::stepped(query, Some(step), reply);
        self.out.works.push(WorkOp::Start { id, owner, start });
    }

    /// Уведомление процессу `sub` и что оно сменило для его ответов.
    pub fn tell(&mut self, sub: &Sub, touch: Touch, run: impl FnOnce(&dyn World) + Send + 'static) {
        fuse::tick();
        let (lane, run) = (sub.lane(), Box::new(run));
        self.out.works.push(WorkOp::Tell { lane, touch, run });
    }

    /// Мир сменился не нашей работой или нашей командой: сохранённые ответы полосы `lane` о том,
    /// что назвал `touch`, устарели. Уведомление процесса старит их само: `tell`.
    pub fn outdate(&mut self, lane: Lane, touch: Touch) {
        fuse::tick();
        self.out.works.push(WorkOp::Outdate { lane, touch });
    }

    /// Запрос или вопрос с местом `slot` не нужен; работу, которая меняет мир, это не снимает.
    pub fn cancel(&mut self, slot: Slot) {
        fuse::tick();
        let owner = C::PART;
        self.out.works.push(WorkOp::Cancel { owner, slot });
    }

    pub fn subscribe<S: Stream>(
        &mut self,
        stream: S,
        item: impl Fn(S::Item) -> C::Msg + Send + Sync + 'static,
    ) -> Sub {
        fuse::tick();
        let (sub, open) = Sub::open(self.out.number(), stream, move |it| item(it).into());
        self.out.works.push(WorkOp::Open(open));
        fuse::point(C::PART, At::Subscribed);

        sub
    }

    /// Вопрос службе `S`; ответ - сообщением `reply`.
    pub fn ask<S: Service>(
        &mut self,
        question: S::Question,
        slot: Slot,
        reply: impl Fn(Reply<S::Reply>) -> C::Msg + Send + Sync + 'static,
    ) {
        fuse::tick();
        let id = AskId(self.out.number());
        let asked = Asked {
            owner: C::PART,
            service: S::PART,
            slot,
            gone: reply(Reply::Gone).into(),
        };
        let asker = Asker::new(id, C::PART, Arc::new(move |answer| reply(answer).into()));
        let msg = S::asked(question, asker).into();
        self.out.works.push(WorkOp::Ask { id, asked });
        self.out.steps.push(Step::Ask { id, msg });
    }

    /// Последний ответ спросившему.
    pub fn answer(&mut self, asker: Asker<C>, reply: Reply<C::Reply>)
    where
        C: Service,
    {
        fuse::tick();
        let (id, msg) = (asker.id, (asker.reply)(reply));
        self.out.steps.push(Step::Answered { id, msg });
    }

    /// Ответ, за которым будут ещё: вопрос остаётся.
    pub fn update(&mut self, asker: &Asker<C>, reply: C::Reply)
    where
        C: Service,
    {
        fuse::tick();
        let (id, msg) = (asker.id, (asker.reply)(Reply::Answered(reply)));
        self.out.steps.push(Step::Updated { id, msg });
    }

    /// Вместо своего ответа - запрос от имени спросившего: его место, его ответы.
    pub fn relay<V: Send + 'static>(
        &mut self,
        asker: Asker<C>,
        query: Query<V>,
        reply: impl Fn(Answer<V>) -> C::Reply + Send + Sync + 'static,
    ) where
        C: Service,
    {
        fuse::tick();
        let Asker { id, reply: to, .. } = asker;
        let start = Start::new(query, Arc::new(move |it| to(Reply::Answered(reply(it)))));
        self.out.works.push(WorkOp::Relay { ask: id, start });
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

impl Delivery<'_> {
    /// Вызов, которым она доставляется; сброс точкой паники не бывает.
    pub(super) fn point(&self) -> Option<At> {
        match self {
            Delivery::Msg(_) => Some(At::Handle),
            Delivery::Event(_) => Some(At::On),
            Delivery::Changed(_) => Some(At::Changed),
            Delivery::Input(..) => Some(At::Input),
            Delivery::Deadline => Some(At::Deadline),
            Delivery::Reset => None,
        }
    }

    /// Экземпляры, о которых она говорит компоненту `part`.
    pub(super) fn keys(&self, part: Part) -> Vec<KeyRef> {
        let Delivery::Changed(keys) = self else {
            return Vec::new();
        };

        keys.iter()
            .filter(|key| watches(part, key))
            .cloned()
            .collect()
    }
}

macro_rules! declare {
    ($($(#[$on:meta])? $name:ident: $field:ident = $path:path;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Part { $($(#[$on])? $name,)+ }

        impl Part {
            pub const ALL: &[Part] = &[$($(#[$on])? Part::$name,)+];
        }

        #[derive(Debug)]
        pub enum Msg { $($(#[$on])? $name(<$path as Component>::Msg),)+ }

        impl Msg {
            pub(super) fn part(&self) -> Part {
                match self { $($(#[$on])? Msg::$name(_) => Part::$name,)+ }
            }
        }

        $($(#[$on])?
        impl From<<$path as Component>::Msg> for Msg {
            fn from(msg: <$path as Component>::Msg) -> Msg {
                Msg::$name(msg)
            }
        })+

        #[derive(Default)]
        pub(super) struct Parts { $($(#[$on])? $field: $path,)+ }

        impl Parts {
            pub(super) fn deliver(
                &mut self,
                part: Part,
                what: Delivery,
                (now, seen): (Instant, Seen),
                out: &mut Out,
            ) {
                match part {
                    $($(#[$on])? Part::$name => {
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

            pub(super) fn under(&self, area: &AreaRef, at: Point, now: Instant, seen: &Seen) -> Option<Under> {
                match area.part {
                    $($(#[$on])? Part::$name => self.$field.under(&area.area, at, now, seen),)+
                }
            }

            pub(super) fn paint(
                &self,
                (area, rect): (&AreaRef, Rect),
                now: Instant,
                seen: &Seen,
                out: &mut Display,
            ) {
                match area.part {
                    $($(#[$on])? Part::$name => self.$field.paint(&area.area, rect, now, seen.look(), seen, out),)+
                }
            }

            pub(super) fn next_deadline(&self, part: Part, now: Instant, seen: &Seen) -> Option<Due> {
                match part { $($(#[$on])? Part::$name => self.$field.next_deadline(now, seen),)+ }
            }

            pub(super) fn view(
                &self,
                part: Part,
                key: &KeyRef,
                seen: &mut super::key::Reader,
            ) -> Option<super::key::Value> {
                match part { $($(#[$on])? Part::$name => self.$field.view(key, seen),)+ }
            }

            pub(super) fn keys(&self, part: Part, out: &mut dyn FnMut(KeyRef)) {
                match part { $($(#[$on])? Part::$name => self.$field.keys(out),)+ }
            }
        }

        pub(super) fn watches(part: Part, key: &KeyRef) -> bool {
            let families = match part { $($(#[$on])? Part::$name => <$path as Component>::WATCHES,)+ };

            families.contains(&key.family())
        }
    };
}

crate::list::components!(declare);

#[cfg(test)]
impl Parts {
    /// Вкладки: файл и открытие, за которым вкладка следует.
    pub(super) fn tabs(&self) -> Vec<(std::path::PathBuf, u64)> {
        self.panes.opened()
    }

    pub(super) fn rows(&self) -> [Vec<std::path::PathBuf>; 2] {
        self.panes.rows()
    }
}

macro_rules! declare_events {
    ($($name:ident = $path:path;)+) => {
        /// События всех владельцев.
        #[derive(Debug)]
        pub enum Event {
            Exec(ExecEvent),
            $($name($path),)+
        }

        $(impl From<$path> for Event {
            fn from(event: $path) -> Event {
                Event::$name(event)
            }
        })+
    };
}

crate::list::events!(declare_events);

macro_rules! declare_services {
    ($($name:ident = $path:path;)+) => {
        /// Вопрос `id` к службе `part` снят; `None` - это не служба.
        pub(super) fn withdrawn(part: Part, id: AskId) -> Option<Msg> {
            match part {
                $(Part::$name => Some(<$path as Service>::withdrawn(id).into()),)+
                _ => None,
            }
        }
    };
}

crate::list::services!(declare_services);
