//! Типаж `Component` и то, что вокруг него: доставки, шаги исполнителя и заказы компонента.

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
    text::UiText,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Deadline {
    pub at: Instant,
    pub redraw: RedrawNeed,
    pub name: &'static str,
}

impl Deadline {
    /// Ближайший из сроков. Если до какого-нибудь из них идёт анимация, кадры нужны и до ближайшего.
    pub fn nearest(deadlines: impl IntoIterator<Item = Option<Deadline>>) -> Option<Deadline> {
        let deadlines: Vec<Deadline> = deadlines.into_iter().flatten().collect();
        let is_animating =
            (deadlines.iter()).any(|deadline| deadline.redraw == RedrawNeed::UntilDeadline);
        let nearest = deadlines.into_iter().min_by_key(|deadline| deadline.at)?;

        Some(match is_animating {
            true => Deadline {
                redraw: RedrawNeed::UntilDeadline,
                ..nearest
            },
            false => nearest,
        })
    }
}

/// Какие кадры нужны компоненту до срока.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RedrawNeed {
    /// Только доставка `deadline` в срок.
    Nothing,
    /// Один кадр в срок: к этому времени нарисованное сменится само.
    AtDeadline,
    /// Кадры один за другим до срока и ещё один после него: идёт анимация.
    UntilDeadline,
}

pub trait Component: ViewSource + Sized + 'static {
    const ID: ComponentId;
    /// Типы видов, за которыми компонент следит.
    const WATCHES: &'static [ViewTypeId];
    type Msg: Debug + Send + Into<Msg> + 'static;
    type Event: Debug + Into<Event> + 'static;

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx<Self>);

    fn on(&mut self, _event: &Event, _cx: &mut Cx<Self>) {}

    /// Вид сменился, появился или исчез.
    fn changed(&mut self, _view_id: &ViewId, _cx: &mut Cx<Self>) {}

    fn input(&mut self, _area: &AreaId, _input: Input, _cx: &mut Cx<Self>) {}

    fn deadline(&mut self, _cx: &mut Cx<Self>) {}

    /// Что в области под точкой; `None` - точка мимо неё, ищут в области ниже.
    fn hit_test(
        &self,
        _area: &AreaId,
        _at: Point,
        _now: Instant,
        _views: &ViewReader,
    ) -> Option<HitInfo> {
        Some(HitInfo::default())
    }

    /// Рисует область в прямоугольнике `rect` окна. Область с несколькими местами рисуется в
    /// каждом. Обрезает по `rect` сам компонент: тень окошка выходит за его место.
    fn paint(
        &self,
        _area: &AreaId,
        _rect: Rect,
        _now: Instant,
        _style: &UiStyle,
        _views: &ViewReader,
        _out: &mut DrawList,
    ) {
    }

    /// Ближайший срок; из нескольких его выбирает `Deadline::nearest`.
    fn next_deadline(&self, _now: Instant, _views: &ViewReader) -> Option<Deadline> {
        None
    }

    fn reset_after_panic(&mut self, cx: &mut Cx<Self>);
}

/// Тип событий или сообщений компонента, у которого их нет.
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
    /// Нажат один модификатор: само по себе это ничего не делает.
    Modifier,
    Press,
    Wheel,
}

/// Ввод пользователя до того, как он достался области.
#[derive(Clone, Debug, PartialEq)]
pub struct UserInput {
    pub kind: UserInputKind,
    /// Область под указателем или с фокусом; `None` - её закрывает затемнение, меню или окошко.
    pub uncovered_area: Option<AreaKey>,
}

impl UserInput {
    pub fn is_key(&self) -> bool {
        matches!(self.kind, UserInputKind::Key | UserInputKind::Modifier)
    }

    /// Взялся ли пользователь за что-то в окне помимо того, чем занят компонент `component`.
    /// Прокрутка и ответ окошку - не новое дело.
    pub fn is_work_beyond(&self, component: ComponentId) -> bool {
        let is_action = matches!(self.kind, UserInputKind::Key | UserInputKind::Press);
        let area = self.uncovered_area.as_ref();

        is_action && area.is_some_and(|area| area.component != component)
    }
}

#[derive(Debug)]
pub enum ExecEvent {
    UserInput(UserInput),
    /// Действие невозможно, с причиной для пользователя.
    ActionRefused(UiText),
    ComponentPanicked(ComponentId),
    /// Сменился язык интерфейса. Виды уже вычислены на новом, а тексты в состоянии компонента - на
    /// прежнем.
    LanguageChanged,
    /// При панике аварийная копия правленого текста не записалась.
    RescueFailed,
    /// Паника в коде вне компонентов или бесконечный цикл сообщений.
    InternalError,
}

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

/// Что сделать, когда окно закрыто.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterExit {
    /// Завершить процесс.
    Quit,
    /// Запустить на его месте установленную версию с тем же проектом.
    Restart,
}

/// То, что исполнитель должен сделать дальше; шаги лежат на его стеке.
pub(super) enum Step {
    Msg(Msg),
    Event(Event),
    /// Виды сменились: `changed` компонентам, которые за ними следят.
    Changed(Vec<ViewId>),
    /// Сброшенный компонент заново получает `changed` по этим видам.
    ResendViews(ComponentId, Vec<ViewId>),
    Input(AreaKey, Input),
    Focus {
        area: AreaKey,
        from_pointer: bool,
    },
    /// Владелец вопроса о файле получает выбор, сделанный в окошке.
    FileQuestionAnswered {
        key: FileQuestionId,
        choice: usize,
    },
    Action(Action, HitSpot, AreaKey),
    CapturePointer(ComponentId, PointerCapture),
    ReleasePointer(ComponentId),
    Window(WindowOp),
    Copy(ClipboardText),
    /// Вопрос службе. Если его отменили до доставки, он не доставляется.
    Ask {
        id: QuestionId,
        msg: Msg,
    },
    /// Сохранённый ответ. Если запрос отменили, он не доставляется.
    CachedAnswer {
        id: RequestId,
        msg: Msg,
    },
    /// Ответ, за которым будут ещё.
    PartialReply {
        id: QuestionId,
        msg: Msg,
    },
    FinalReply {
        id: QuestionId,
        msg: Msg,
    },
    Exit(AfterExit),
    Project(std::path::PathBuf),
}

/// Что компонент заказал за одну доставку.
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

    /// Оставляет от заказанного только новые подписки.
    pub(super) fn new_subscriptions(self) -> Vec<NewSubscription> {
        let new_subscriptions = self.works.into_iter().filter_map(|op| match op {
            WorkOp::Subscribe(subscription) => Some(subscription),
            _ => None,
        });

        new_subscriptions.collect()
    }

    fn next_number(&mut self) -> u64 {
        self.last_number += 1;

        self.last_number
    }
}

/// Что осталось от доставки, прерванной паникой.
#[derive(Default)]
pub(super) struct InterruptedDelivery {
    /// Виды, о смене которых она сообщала.
    pub(super) view_ids: Vec<ViewId>,
    /// Заказанные в ней подписки.
    pub(super) new_subscriptions: Vec<NewSubscription>,
}

/// Контекст одной доставки компоненту `C`: чтение опубликованного и заказ всего остального.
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
                delivery: Delivery,
                (now, views): (Instant, ViewReader),
                effects: &mut Effects,
            ) {
                match component {
                    $($(#[$on])? ComponentId::$name => {
                        let (recipient, cx) = (&mut self.$field, &mut Cx::new(now, views, effects));
                        match delivery {
                            Delivery::Msg(Msg::$name(msg)) => recipient.handle(msg, cx),
                            Delivery::Msg(msg) => unreachable!("{msg:?} не для {component:?}"),
                            Delivery::Event(event) => recipient.on(event, cx),
                            Delivery::Changed(view_ids) => {
                                for view_id in view_ids.iter().filter(|view_id| watches(component, view_id)) {
                                    recipient.changed(view_id, cx);
                                }
                            }
                            Delivery::Input(area, input) => recipient.input(area, input, cx),
                            Delivery::Deadline => recipient.deadline(cx),
                            Delivery::Reset => recipient.reset_after_panic(cx),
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
                view_id: &ViewId,
                views: &mut super::published::TrackingReader,
            ) -> Option<super::published::ViewValue> {
                match component { $($(#[$on])? ComponentId::$name => self.$field.compute_view(view_id, views),)+ }
            }

            pub(super) fn view_ids(&self, component: ComponentId, out: &mut dyn FnMut(ViewId)) {
                match component { $($(#[$on])? ComponentId::$name => self.$field.view_ids(out),)+ }
            }
        }

        pub(super) fn watches(component: ComponentId, view_id: &ViewId) -> bool {
            let view_types = match component { $($(#[$on])? ComponentId::$name => <$path as Component>::WATCHES,)+ };

            view_types.contains(&view_id.view_type())
        }
    };
}

crate::registry::components!(declare);

#[cfg(test)]
impl Components {
    /// Файл каждой вкладки и номер открытия, к которому она относится.
    pub(super) fn tabs(&self) -> Vec<(std::path::PathBuf, u64)> {
        self.panes.opening_ids()
    }

    pub(super) fn rows(&self) -> Vec<Vec<std::path::PathBuf>> {
        self.panes.rows()
    }
}

macro_rules! declare_events {
    ($($name:ident = $path:path;)+) => {
        /// События всех компонентов.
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
        /// Сообщение службе `component` о том, что вопрос `id` отменён; `None` - компонент не
        /// служба.
        pub(super) fn withdrawn_msg(component: ComponentId, id: QuestionId) -> Option<Msg> {
            match component {
                $(ComponentId::$name => Some(<$path as Service>::withdrawn_msg(id).into()),)+
                _ => None,
            }
        }
    };
}

crate::registry::services!(declare_services);

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "часы тестов")]
mod tests {
    use std::time::Duration;

    use super::*;

    /// Анимация не задерживает более раннего срока, а кадры до него идут.
    #[test]
    fn animation_does_not_delay_an_earlier_deadline() {
        let work = Deadline {
            at: Instant::now(),
            redraw: RedrawNeed::Nothing,
            name: "работа",
        };
        let scroll = Deadline {
            at: work.at + Duration::from_secs(1),
            redraw: RedrawNeed::UntilDeadline,
            name: "прокрутка",
        };
        for pair in [[work, scroll], [scroll, work]] {
            let expected = Deadline {
                redraw: RedrawNeed::UntilDeadline,
                ..work
            };
            assert_eq!(Deadline::nearest(pair.map(Some)), Some(expected));
        }
        assert_eq!(Deadline::nearest([None, Some(work)]), Some(work));
        assert_eq!(Deadline::nearest([None, None]), None);
    }
}
