//! Компонент, его доставки и эффекты.

mod delivery;

use std::{collections::BTreeSet, fmt::Debug, marker::PhantomData, sync::Arc, time::Instant};

use super::{
    ComponentCall,
    ask::{QuestionId, Reply, Responder, Service},
    input::{Action, HitInfo, Input, InputSource, PointerCapture, ResizeDirection},
    panic_injection,
    published::{StoredView, ViewId, ViewReader, ViewTypeId},
    tracked::ViewSource,
    view::{AreaId, AreaRef, FileQuestionId, Point, Rect},
    work::{
        Answer, Invalidation, NewSubscription, OpenQuestion, PreparedQuery, ProgressReplyFn, Query,
        RequestId, RequestSlot, Subscription, SubscriptionSource, WorkOp, WorkQueue,
    },
};
use crate::system::{ClipboardRead, ClipboardText, System};
pub(super) use delivery::Delivery;
use pepe_ui::{
    draw::{DrawList, Fonts, UiStyle},
    text::{UiText, t},
};

/// Срок владельца.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Deadline {
    pub at: Instant,
    pub redraw: RedrawNeed,
    pub name: &'static str,
}

/// Кадры, которых хочет срок.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RedrawNeed {
    /// К сроку нужна доставка `deadline`.
    Nothing,
    /// Один кадр в срок: нарисованное к нему сменится само.
    AtDeadline,
    /// Кадры всё время до срока и один после: нарисованное едет.
    UntilDeadline,
}

pub trait Component: ViewSource + Sized + 'static {
    const ID: ComponentId;
    /// Семейства, за которыми следит.
    const WATCHES: &'static [ViewTypeId];
    type Msg: Debug + Send + Into<Msg> + 'static;
    type Event: Debug + Into<Event> + 'static;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx<Self>);

    fn on(&mut self, _event: &Event, _cx: &mut Cx<Self>) {}

    /// Экземпляр сменился, появился или исчез.
    fn changed(&mut self, _key: &ViewId, _cx: &mut Cx<Self>) {}

    fn input(&mut self, _area: &AreaId, _input: Input, _cx: &mut Cx<Self>) {}

    fn deadline(&mut self, _cx: &mut Cx<Self>) {}

    /// Что под точкой места области; `None` - точка мимо неё, ищется ниже.
    fn hit_test(
        &self,
        _area: &AreaId,
        _at: Point,
        _now: Instant,
        _seen: &ViewReader,
    ) -> Option<HitInfo> {
        Some(HitInfo::default())
    }

    /// Нарисованное области в месте `rect` окна; у области с несколькими местами - по разу на
    /// каждое. Обрезает по `rect` сам владелец: тень окошка выходит за его место.
    fn paint(
        &self,
        _area: &AreaId,
        _rect: Rect,
        _now: Instant,
        _look: &UiStyle,
        _seen: &ViewReader,
        _out: &mut DrawList,
    ) {
    }

    /// Ближайший срок; кадры до срока важнее ближнего срока без них.
    fn next_deadline(&self, _now: Instant, _seen: &ViewReader) -> Option<Deadline> {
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
pub enum UserInputKind {
    Key,
    Press,
    Wheel,
}

#[derive(Debug)]
pub enum ExecEvent {
    /// Действие пользователя.
    UserInput(UserInputKind),
    /// Действия не сделать: почему.
    ActionRefused(UiText),
    ComponentPanicked(ComponentId),
    /// Упал код вне компонентов, или сообщения пошли по кругу.
    InternalError,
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
    Changed(Vec<ViewId>),
    /// Живые экземпляры и экземпляры оборванной доставки - сброшенному.
    ResendViews(ComponentId, Vec<ViewId>),
    Input(AreaRef, Input),
    Focus {
        area: AreaRef,
        pointer: bool,
    },
    /// Выбор в окошке стоящего вопроса - владельцу вопроса.
    FileQuestionAnswered {
        key: FileQuestionId,
        choice: usize,
    },
    Action(Action, InputSource, AreaRef),
    /// Нажатая область компонента захватывает указатель.
    CapturePointer(ComponentId, PointerCapture),
    /// Компоненту захваченный указатель не нужен.
    ReleasePointer(ComponentId),
    Window(WindowOp),
    /// Текст - в буфер обмена.
    Copy(ClipboardText),
    /// Вопрос службе; снятый до доставки - не доставляется.
    Ask {
        id: QuestionId,
        msg: Msg,
    },
    /// Сохранённый ответ; отменённому запросу - не доставляется.
    CachedAnswer {
        id: RequestId,
        msg: Msg,
    },
    /// Не последний ответ спросившему.
    PartialReply {
        id: QuestionId,
        msg: Msg,
    },
    FinalReply {
        id: QuestionId,
        msg: Msg,
    },
    Exit,
    /// Открыт другой проект.
    Project(std::path::PathBuf),
}

/// Что доставка сделала: тронутое, работа, шаги.
pub(super) struct Effects {
    pub(super) touched_views: BTreeSet<ViewId>,
    pub(super) works: Vec<WorkOp>,
    pub(super) steps: Vec<Step>,
    /// Следующий номер запроса, вопроса, подписки.
    pub(super) last_number: u64,
}

impl Effects {
    pub(super) fn new(last_number: u64) -> Self {
        Effects {
            touched_views: BTreeSet::new(),
            works: Vec::new(),
            steps: Vec::new(),
            last_number,
        }
    }

    /// Заказанные подписки; остальное заказанное выброшено.
    pub(super) fn new_subscriptions(self) -> Vec<NewSubscription> {
        let opens = self.works.into_iter().filter_map(|op| match op {
            WorkOp::Subscribe(open) => Some(open),
            _ => None,
        });

        opens.collect()
    }

    fn next_number(&mut self) -> u64 {
        self.last_number += 1;

        self.last_number
    }
}

/// Что осталось от оборванной доставки.
#[derive(Default)]
pub(super) struct InterruptedDelivery {
    /// Экземпляры, о которых она говорила.
    pub(super) view_ids: Vec<ViewId>,
    /// Заказанные в ней подписки.
    pub(super) new_subscriptions: Vec<NewSubscription>,
}

/// Чтение чужого и эффекты одной доставки компонента `C`.
pub struct Cx<'a, C> {
    pub now: Instant,
    views: ViewReader<'a>,
    effects: &'a mut Effects,
    owner: PhantomData<fn(C)>,
}

impl<'a, C: Component> Cx<'a, C> {
    pub(super) fn new(now: Instant, views: ViewReader<'a>, effects: &'a mut Effects) -> Self {
        Cx {
            now,
            views,
            effects,
            owner: PhantomData,
        }
    }

    pub(super) fn touch(&mut self, key: ViewId) {
        self.effects.touched_views.insert(key);
    }

    pub fn views(&self) -> ViewReader<'a> {
        self.views
    }

    pub fn read<K: StoredView>(&self, id: &K::Id) -> Option<&'a K::Value> {
        self.views.read::<K>(id)
    }

    pub fn ids<K: StoredView>(&self) -> impl Iterator<Item = &'a K::Id> + use<'a, K, C> {
        self.views.ids::<K>()
    }

    pub fn fonts(&self) -> &'a Fonts {
        self.views.fonts()
    }

    /// Цвета, размеры и подписи клавиш.
    pub fn look(&self) -> &'a UiStyle {
        self.views.look()
    }

    pub fn send(&mut self, msg: impl Into<Msg>) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Msg(msg.into()));
    }

    pub fn emit(&mut self, event: C::Event) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Event(event.into()));
    }

    /// Клавиши - области `area`; у строки, которая их взяла, просьба их не отнимает.
    pub fn focus(&mut self, area: AreaRef) {
        panic_injection::checkpoint();
        let pointer = false;
        self.effects.steps.push(Step::Focus { area, pointer });
    }

    /// Действие - области `at` или её предку, затем дому.
    pub fn act(&mut self, act: Action, source: InputSource, at: AreaRef) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Action(act, source, at));
    }

    /// Нажатая область захватывает указатель до отпускания: зовётся в доставке нажатия.
    pub fn capture_pointer(&mut self, grab: PointerCapture) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::CapturePointer(C::ID, grab));
    }

    /// Захваченный указатель больше не нужен: шагов протяжки и отпускания не будет.
    pub fn release_pointer(&mut self) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::ReleasePointer(C::ID));
    }

    pub fn window(&mut self, op: WindowOp) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Window(op));
    }

    /// Текст - в буфер обмена: его ждать не надо, а прежнее чтение буфера запись не обгонит.
    pub fn copy(&mut self, clip: impl Into<ClipboardText>) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Copy(clip.into()));
    }

    /// Чтение буфера обмена: несколько идут по порядку просьб, копия за ними их не меняет.
    pub fn paste(&mut self, reply: impl Fn(ClipboardRead) -> C::Msg + Send + Sync + 'static) {
        self.query(Query::paste(), move |answer| {
            reply(match answer {
                Answer::Fresh(pasted) | Answer::Cached(pasted) => pasted,
                Answer::Failed => Err(t(UiText::ClipboardStopped).into()),
            })
        });
    }

    /// Действия не сделать: причина - пользователю.
    pub fn refuse(&mut self, why: UiText) {
        panic_injection::checkpoint();
        self.effects
            .steps
            .push(Step::Event(Event::Exec(ExecEvent::ActionRefused(why))));
    }

    pub fn answer_file_question(&mut self, key: FileQuestionId, choice: usize) {
        panic_injection::checkpoint();
        self.effects
            .steps
            .push(Step::FileQuestionAnswered { key, choice });
    }

    /// Окно закрывается: ввода нет, начатое доходит до конца.
    pub fn exit(&mut self) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Exit);
    }

    /// Открыт проект `root`: корень публикует исполнитель, просит один `Session`, когда `Guard`
    /// согласился.
    pub fn set_project(&mut self, root: std::path::PathBuf) {
        panic_injection::checkpoint();
        self.effects.steps.push(Step::Project(root));
    }

    /// Запрос полосе: сохранённый ответ, если полоса его помнит, затем свежий или отказ.
    pub fn query<V: Send + 'static>(
        &mut self,
        query: Query<V>,
        reply: impl Fn(Answer<V>) -> C::Msg + Send + Sync + 'static,
    ) {
        panic_injection::checkpoint();
        let reply = Arc::new(move |answer| reply(answer).into());
        let (id, owner) = (RequestId(self.effects.next_number()), C::ID);
        let start = PreparedQuery::new(query, reply);
        self.effects.works.push(WorkOp::Start {
            id,
            owner,
            query: start,
        });
    }

    /// Запрос работы с ходом (`Query::stepped`): номера шагов - сообщениями `step` до ответа.
    pub fn query_with_progress<V: Send + 'static>(
        &mut self,
        query: Query<V>,
        step: impl Fn(usize) -> C::Msg + Send + Sync + 'static,
        reply: impl Fn(Answer<V>) -> C::Msg + Send + Sync + 'static,
    ) {
        panic_injection::checkpoint();
        let reply = Arc::new(move |answer| reply(answer).into());
        let step: ProgressReplyFn = Arc::new(move |number| step(number).into());
        let (id, owner) = (RequestId(self.effects.next_number()), C::ID);
        let start = PreparedQuery::with_progress(query, Some(step), reply);
        self.effects.works.push(WorkOp::Start {
            id,
            owner,
            query: start,
        });
    }

    /// Уведомление процессу `sub` и что оно сменило для его ответов.
    pub fn notify(
        &mut self,
        sub: &Subscription,
        touch: Invalidation,
        run: impl FnOnce(&dyn System) + Send + 'static,
    ) {
        panic_injection::checkpoint();
        let (lane, run) = (sub.queue(), Box::new(run));
        self.effects.works.push(WorkOp::Notify {
            queue: lane,
            invalidation: touch,
            run,
        });
    }

    /// Мир сменился не нашей работой или нашей командой: сохранённые ответы полосы `lane` о том,
    /// что назвал `touch`, устарели. Уведомление процесса старит их само: `tell`.
    pub fn invalidate_answers(&mut self, lane: WorkQueue, touch: Invalidation) {
        panic_injection::checkpoint();
        self.effects.works.push(WorkOp::Invalidate {
            queue: lane,
            invalidation: touch,
        });
    }

    /// Запрос или вопрос с местом `slot` не нужен; работу, которая меняет мир, это не снимает.
    pub fn cancel(&mut self, slot: RequestSlot) {
        panic_injection::checkpoint();
        let owner = C::ID;
        self.effects.works.push(WorkOp::Cancel { owner, slot });
    }

    pub fn subscribe<S: SubscriptionSource>(
        &mut self,
        stream: S,
        item: impl Fn(S::Item) -> C::Msg + Send + Sync + 'static,
    ) -> Subscription {
        panic_injection::checkpoint();
        let (sub, open) = Subscription::open(self.effects.next_number(), stream, move |it| {
            item(it).into()
        });
        self.effects.works.push(WorkOp::Subscribe(open));
        panic_injection::checkpoint_at(C::ID, ComponentCall::Subscribed);

        sub
    }

    /// Вопрос службе `S`; ответ - сообщением `reply`.
    pub fn ask<S: Service>(
        &mut self,
        question: S::Question,
        slot: RequestSlot,
        reply: impl Fn(Reply<S::Reply>) -> C::Msg + Send + Sync + 'static,
    ) {
        panic_injection::checkpoint();
        let id = QuestionId(self.effects.next_number());
        let asked = OpenQuestion {
            owner: C::ID,
            service: S::ID,
            slot,
            on_service_reset: reply(Reply::ServiceReset).into(),
        };
        let asker = Responder::new(id, C::ID, Arc::new(move |answer| reply(answer).into()));
        let msg = S::question_msg(question, asker).into();
        self.effects.works.push(WorkOp::Ask {
            id,
            question: asked,
        });
        self.effects.steps.push(Step::Ask { id, msg });
    }

    /// Последний ответ спросившему.
    pub fn answer(&mut self, asker: Responder<C>, reply: Reply<C::Reply>)
    where
        C: Service,
    {
        panic_injection::checkpoint();
        let (id, msg) = (asker.id, (asker.reply)(reply));
        self.effects.steps.push(Step::FinalReply { id, msg });
    }

    /// Ответ, за которым будут ещё: вопрос остаётся.
    pub fn answer_partially(&mut self, asker: &Responder<C>, reply: C::Reply)
    where
        C: Service,
    {
        panic_injection::checkpoint();
        let (id, msg) = (asker.id, (asker.reply)(Reply::Answered(reply)));
        self.effects.steps.push(Step::PartialReply { id, msg });
    }

    /// Вместо своего ответа - запрос от имени спросившего: его место, его ответы.
    pub fn answer_with_query<V: Send + 'static>(
        &mut self,
        asker: Responder<C>,
        query: Query<V>,
        reply: impl Fn(Answer<V>) -> C::Reply + Send + Sync + 'static,
    ) where
        C: Service,
    {
        panic_injection::checkpoint();
        let Responder { id, reply: to, .. } = asker;
        let start = PreparedQuery::new(query, Arc::new(move |it| to(Reply::Answered(reply(it)))));
        self.effects.works.push(WorkOp::AnswerWithQuery {
            question: id,
            query: start,
        });
    }
}
macro_rules! declare {
    ($($(#[$on:meta])? $name:ident: $field:ident = $path:path;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum ComponentId { $($(#[$on])? $name,)+ }

        impl ComponentId {
            pub const ALL: &[ComponentId] = &[$($(#[$on])? ComponentId::$name,)+];
        }

        #[derive(Debug)]
        pub enum Msg { $($(#[$on])? $name(<$path as Component>::Msg),)+ }

        impl Msg {
            pub(super) fn recipient(&self) -> ComponentId {
                match self { $($(#[$on])? Msg::$name(_) => ComponentId::$name,)+ }
            }
        }

        $($(#[$on])?
        impl From<<$path as Component>::Msg> for Msg {
            fn from(msg: <$path as Component>::Msg) -> Msg {
                Msg::$name(msg)
            }
        })+

        #[derive(Default)]
        pub(super) struct Components { $($(#[$on])? $field: $path,)+ }

        impl Components {
            pub(super) fn deliver(
                &mut self,
                part: ComponentId,
                what: Delivery,
                (now, seen): (Instant, ViewReader),
                out: &mut Effects,
            ) {
                match part {
                    $($(#[$on])? ComponentId::$name => {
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

            pub(super) fn hit_test(&self, area: &AreaRef, at: Point, now: Instant, seen: &ViewReader) -> Option<HitInfo> {
                match area.component {
                    $($(#[$on])? ComponentId::$name => self.$field.hit_test(&area.area, at, now, seen),)+
                }
            }

            pub(super) fn paint(
                &self,
                (area, rect): (&AreaRef, Rect),
                now: Instant,
                seen: &ViewReader,
                out: &mut DrawList,
            ) {
                match area.component {
                    $($(#[$on])? ComponentId::$name => self.$field.paint(&area.area, rect, now, seen.look(), seen, out),)+
                }
            }

            pub(super) fn next_deadline(&self, part: ComponentId, now: Instant, seen: &ViewReader) -> Option<Deadline> {
                match part { $($(#[$on])? ComponentId::$name => self.$field.next_deadline(now, seen),)+ }
            }

            pub(super) fn compute_view(
                &self,
                part: ComponentId,
                key: &ViewId,
                seen: &mut super::published::TrackingReader,
            ) -> Option<super::published::ViewValue> {
                match part { $($(#[$on])? ComponentId::$name => self.$field.compute_view(key, seen),)+ }
            }

            pub(super) fn view_ids(&self, part: ComponentId, out: &mut dyn FnMut(ViewId)) {
                match part { $($(#[$on])? ComponentId::$name => self.$field.view_ids(out),)+ }
            }
        }

        pub(super) fn watches(part: ComponentId, key: &ViewId) -> bool {
            let families = match part { $($(#[$on])? ComponentId::$name => <$path as Component>::WATCHES,)+ };

            families.contains(&key.view_type())
        }
    };
}

crate::registry::components!(declare);

#[cfg(test)]
impl Components {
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

crate::registry::events!(declare_events);

macro_rules! declare_services {
    ($($name:ident = $path:path;)+) => {
        /// Вопрос `id` к службе `part` снят; `None` - это не служба.
        pub(super) fn withdrawn_msg(part: ComponentId, id: QuestionId) -> Option<Msg> {
            match part {
                $(ComponentId::$name => Some(<$path as Service>::withdrawn_msg(id).into()),)+
                _ => None,
            }
        }
    };
}

crate::registry::services!(declare_services);
