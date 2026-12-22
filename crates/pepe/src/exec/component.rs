//! Компонент, его доставки и эффекты.

mod context;
mod delivery;

use std::{collections::BTreeSet, fmt::Debug, marker::PhantomData, sync::Arc, time::Instant};

use super::{
    ComponentCall,
    ask::{QuestionId, Reply, Responder, Service},
    input::{Action, HitInfo, HitSpot, Input, PointerCapture, ResizeDirection},
    panic_injection,
    published::{StoredView, ViewId, ViewReader, ViewTypeId},
    tracked::ViewSource,
    view::{AreaId, AreaKey, FileQuestionId, Point, Rect},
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
    /// Кадры всё время до срока и один после: нарисованное плавно движется.
    UntilDeadline,
}

pub trait Component: ViewSource + Sized + 'static {
    const ID: ComponentId;
    /// Роды видов, за которыми следит.
    const WATCHES: &'static [ViewTypeId];
    type Msg: Debug + Send + Into<Msg> + 'static;
    type Event: Debug + Into<Event> + 'static;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx<Self>);

    fn on(&mut self, _event: &Event, _cx: &mut Cx<Self>) {}

    /// Вид сменился, появился или исчез.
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
    /// Паника в коде вне компонентов или бесконечный цикл сообщений.
    InternalError,
}

/// Просьба к окну.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowOp {
    /// Окно идёт за указателем, пока кнопка зажата.
    DragMove,
    /// Граница окна идёт за указателем.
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
    /// Живые виды и виды прерванной доставки - сброшенному.
    ResendViews(ComponentId, Vec<ViewId>),
    Input(AreaKey, Input),
    Focus {
        area: AreaKey,
        pointer: bool,
    },
    /// Выбор в окошке вопроса о файле - владельцу вопроса.
    FileQuestionAnswered {
        key: FileQuestionId,
        choice: usize,
    },
    Action(Action, HitSpot, AreaKey),
    /// Нажатая область компонента захватывает указатель.
    CapturePointer(ComponentId, PointerCapture),
    /// Компоненту захваченный указатель не нужен.
    ReleasePointer(ComponentId),
    Window(WindowOp),
    /// Текст - в буфер обмена.
    Copy(ClipboardText),
    /// Вопрос службе; отменённый до доставки - не доставляется.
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

/// Что доставка сделала: изменённое, работа, шаги.
pub(super) struct Effects {
    pub(super) touched_views: BTreeSet<ViewId>,
    pub(super) works: Vec<WorkOp>,
    pub(super) steps: Vec<Step>,
    /// Последний выданный номер запроса, вопроса, подписки.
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

    /// Начатые подписки; остальное, что просили, выброшено.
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

/// Что осталось от прерванной доставки.
#[derive(Default)]
pub(super) struct InterruptedDelivery {
    /// Виды, о которых она говорила.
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
                component: ComponentId,
                what: Delivery,
                (now, views): (Instant, ViewReader),
                out: &mut Effects,
            ) {
                match component {
                    $($(#[$on])? ComponentId::$name => {
                        let (it, cx) = (&mut self.$field, &mut Cx::new(now, views, out));
                        match what {
                            Delivery::Msg(Msg::$name(msg)) => it.handle(msg, cx),
                            Delivery::Msg(msg) => unreachable!("{msg:?} не для {component:?}"),
                            Delivery::Event(event) => it.on(event, cx),
                            Delivery::Changed(keys) => {
                                for key in keys.iter().filter(|key| watches(component, key)) {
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

            pub(super) fn hit_test(&self, area: &AreaKey, at: Point, now: Instant, views: &ViewReader) -> Option<HitInfo> {
                match area.component {
                    $($(#[$on])? ComponentId::$name => self.$field.hit_test(&area.area, at, now, views),)+
                }
            }

            pub(super) fn paint(
                &self,
                (area, rect): (&AreaKey, Rect),
                now: Instant,
                views: &ViewReader,
                out: &mut DrawList,
            ) {
                match area.component {
                    $($(#[$on])? ComponentId::$name => self.$field.paint(&area.area, rect, now, views.style(), views, out),)+
                }
            }

            pub(super) fn next_deadline(&self, component: ComponentId, now: Instant, views: &ViewReader) -> Option<Deadline> {
                match component { $($(#[$on])? ComponentId::$name => self.$field.next_deadline(now, views),)+ }
            }

            pub(super) fn compute_view(
                &self,
                component: ComponentId,
                key: &ViewId,
                views: &mut super::published::TrackingReader,
            ) -> Option<super::published::ViewValue> {
                match component { $($(#[$on])? ComponentId::$name => self.$field.compute_view(key, views),)+ }
            }

            pub(super) fn view_ids(&self, component: ComponentId, out: &mut dyn FnMut(ViewId)) {
                match component { $($(#[$on])? ComponentId::$name => self.$field.view_ids(out),)+ }
            }
        }

        pub(super) fn watches(component: ComponentId, key: &ViewId) -> bool {
            let view_types = match component { $($(#[$on])? ComponentId::$name => <$path as Component>::WATCHES,)+ };

            view_types.contains(&key.view_type())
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
        /// Вопрос `id` к службе `part` отменён; `None` - это не служба.
        pub(super) fn withdrawn_msg(part: ComponentId, id: QuestionId) -> Option<Msg> {
            match part {
                $(ComponentId::$name => Some(<$path as Service>::withdrawn_msg(id).into()),)+
                _ => None,
            }
        }
    };
}

crate::registry::services!(declare_services);
