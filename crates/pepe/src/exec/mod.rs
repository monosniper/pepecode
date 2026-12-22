//! Исполнитель: стек шагов, публикация, ввод, работа, кадр, паники.

mod area_stack;
mod ask;
mod component;
pub mod input;
pub mod panic_injection;
mod publish;
mod published;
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

pub use ask::{QuestionId, Reply, Responder, Service};
pub use component::{
    Component, ComponentId, Cx, Deadline, Event, ExecEvent, Msg, Never, RedrawNeed, UserInputKind,
    WindowOp,
};
pub use published::{
    AnyPublisher, CanBePublishedBy, Published, SinglePublisher, StoredView, TrackingReader, ViewId,
    ViewReader, ViewType, ViewTypeId, ViewValue,
};
pub(crate) use tracked::views_from_state;
pub use tracked::{ComputeView, TrackedMap, TrackedState, ViewSource};

use crate::system::System;
use area_stack::AreaStack;
use component::{Components, Delivery, Effects, InterruptedDelivery, Step};
use input::{CursorIcon, HitInfo, Input, Mods, PointerState};
use pepe_ui::draw::{DrawList, FontDatabase, Fonts, Raster};
use view::{AreaKey, Point, PointerTargetView, Rect, WindowView};
use work::{BackgroundMessage, FinishedWork, RunnableWork, WorkOp, Works};

/// Шагов стека за одно событие; больше - бесконечный цикл сообщений.
pub(crate) const MAX_STEPS: usize = 100_000;

/// Столько паник за `PANIC_WINDOW` - несколько паник подряд: выход.
const MAX_PANICS: usize = 3;
pub(crate) const PANIC_WINDOW: Duration = Duration::from_secs(10);

/// Вызов кода компонента.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ComponentCall {
    Handle,
    OnEvent,
    Changed,
    Input,
    Deadline,
    ComputeView,
    HitTest,
    Paint,
    NextDeadline,
    /// Подписка начата, её значение ещё не в состоянии.
    Subscribed,
}

impl ComponentCall {
    pub const ALL: &[ComponentCall] = &[
        ComponentCall::Handle,
        ComponentCall::OnEvent,
        ComponentCall::Changed,
        ComponentCall::Input,
        ComponentCall::Deadline,
        ComponentCall::ComputeView,
        ComponentCall::HitTest,
        ComponentCall::Paint,
        ComponentCall::NextDeadline,
        ComponentCall::Subscribed,
    ];
}

/// Счётчики для сценариев.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct Counts {
    /// Пересчёты по видам.
    pub views: BTreeMap<ViewId, usize>,
    /// Доставки по компонентам.
    pub deliveries: BTreeMap<ComponentId, usize>,
    /// Ввод в области по порядку.
    pub inputs: Vec<(AreaKey, Input)>,
}

/// Владелец области запаниковал, отвечая на вопрос.
struct OwnerPanicked;

pub struct Exec {
    system: Arc<dyn System>,
    fonts: Fonts,
    raster: Raster,
    components: Components,
    published: Published,
    dependency_graph: publish::DependencyGraph,
    step_stack: Vec<Step>,
    area_stack: AreaStack,
    pointer: PointerState,
    /// Просьбы к окну с прошлого `take_window_ops`.
    window_ops: Vec<WindowOp>,
    works: Works,
    background_messages: mpsc::Receiver<BackgroundMessage>,
    now: Instant,
    /// Последний выданный номер запроса, вопроса, подписки.
    last_number: u64,
    /// Когда паниковали за `PANIC_WINDOW`.
    recent_panics: Vec<Instant>,
    /// Просили выйти: ввода нет, начатое доходит до конца.
    exit_requested: bool,
    /// Несколько паник подряд: стек не исполняется.
    crashed: bool,
    /// Версия опубликованного, по которой нарисован кадр; `None` - кадр не целый.
    painted_version: Option<u64>,
    /// В прошлой обработке события что-то плавно двигалось.
    was_animating: bool,
    /// Когда нарисованное сменится само.
    next_frame_at: Option<Instant>,
    frame: Vec<(AreaKey, DrawList)>,
    frame_count: usize,
    #[cfg(test)]
    pub counts: Counts,
    /// Порядок получателей обратный.
    reverse_order: bool,
}

/// Запуск и внешние события.
impl Exec {
    pub fn new(
        system: Arc<dyn System>,
        root: PathBuf,
        window: WindowView,
        reverse_order: bool,
    ) -> Self {
        let (sender, background_messages) = mpsc::channel();
        let now = system.now();
        let mut published = Published::new();
        published.put(&ViewId::Window(()), Some(ViewValue::Window(window)));
        published.put(&ViewId::Project(()), Some(ViewValue::Project(root)));
        published.put(
            &ViewId::PointerTarget(()),
            Some(ViewValue::PointerTarget(PointerTargetView::default())),
        );
        published.put(&ViewId::Tooltip(()), Some(ViewValue::Tooltip(None)));
        published.put(
            &ViewId::HeldModifiers(()),
            Some(ViewValue::HeldModifiers(Mods::NONE)),
        );
        published.put(
            &ViewId::WorkIndicators(()),
            Some(ViewValue::WorkIndicators(Vec::new())),
        );

        Exec {
            system,
            fonts: Fonts::new(),
            raster: Raster::default(),
            components: Components::default(),
            published,
            dependency_graph: Default::default(),
            step_stack: Vec::new(),
            area_stack: AreaStack::default(),
            pointer: PointerState::default(),
            window_ops: Vec::new(),
            works: Works::new(sender),
            background_messages,
            now,
            last_number: 0,
            recent_panics: Vec::new(),
            exit_requested: false,
            crashed: false,
            painted_version: None,
            was_animating: false,
            next_frame_at: None,
            frame: Vec::new(),
            frame_count: 0,
            #[cfg(test)]
            counts: Counts::default(),
            reverse_order,
        }
    }

    /// Первая обработка события: начальное состояние опубликовано, наблюдатели видят всё как
    /// появление.
    pub fn start(&mut self) {
        self.begin();
        self.push(Step::Changed(vec![ViewId::Window(()), ViewId::Project(())]));
        self.publish(self.all_view_ids(), Vec::new());
        self.finish();
    }

    /// Виды всех компонентов.
    fn all_view_ids(&self) -> Vec<ViewId> {
        let mut keys = Vec::new();
        for &component in ComponentId::ALL {
            self.components
                .view_ids(component, &mut |key| keys.push(key));
        }

        keys
    }

    /// Окно другое: размер, масштаб, развёрнутость, фокус.
    pub fn window(&mut self, window: WindowView) {
        self.begin();
        self.publish([], vec![(ViewId::Window(()), ViewValue::Window(window))]);
        self.finish();
    }

    /// Пришли шрифты системы: у символов, которых в своих нет, другая ширина.
    pub fn system_fonts(&mut self, base: &FontDatabase) {
        self.begin();
        self.fonts.system(base);
        self.painted_version = None;
        self.publish(self.all_view_ids(), Vec::new());
        self.finish();
    }

    /// Открыт другой проект.
    pub fn set_project(&mut self, root: PathBuf) {
        if !self.takes_input() {
            return;
        }
        self.begin();
        self.publish([], vec![(ViewId::Project(()), ViewValue::Project(root))]);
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
    pub fn work_finished(&mut self, done: FinishedWork) {
        self.begin();
        if let Some(msg) = self.works.finish_work(done, &*self.system) {
            self.push(Step::Msg(msg));
        }
        self.finish();
    }

    /// Одно пришедшее само - значение подписки или ответ процесса, если оно есть.
    pub fn receive_background(&mut self) -> bool {
        let Ok(arrival) = self.background_messages.try_recv() else {
            return false;
        };
        self.begin();
        if let Some(msg) = self.works.accept_background(arrival) {
            self.push(Step::Msg(msg));
        }
        self.finish();

        true
    }

    /// Пробуждение: наступившие сроки, кадр плавного движения.
    pub fn wake(&mut self) {
        self.begin();
        self.autoscroll_step();
        for component in self.delivery_order() {
            if !self.crashed
                && self
                    .component_deadline(component)
                    .is_some_and(|due| due.at <= self.now)
            {
                self.deliver(component, Delivery::Deadline);
                self.run();
            }
        }
        self.finish();
    }

    /// Когда проснуться; пока что-то плавно движется - сразу.
    pub fn sleep_until(&mut self) -> Option<Instant> {
        self.sleep_until_except(None)
    }

    /// Когда проснуться, не считая сроков компонента `but`.
    pub fn sleep_until_except(&mut self, but: Option<ComponentId>) -> Option<Instant> {
        let now = self.now;
        loop {
            let pointing = self.pointer.next_deadline();
            let parts = ComponentId::ALL
                .iter()
                .filter(|&&component| Some(component) != but);
            let due: Vec<Deadline> = parts
                .filter_map(|&component| self.component_deadline(component))
                .collect();
            let next = due
                .into_iter()
                .map(|due| match due.redraw {
                    RedrawNeed::UntilDeadline => now,
                    RedrawNeed::AtDeadline | RedrawNeed::Nothing => due.at,
                })
                .chain(pointing)
                .min();
            if self.step_stack.is_empty() {
                return next;
            }
            self.finish();
        }
    }

    /// Паника в коде вне компонентов: правки - в каталог восстановления, несколько паник подряд -
    /// выход.
    pub fn handle_internal_panic(&mut self) {
        self.begin();
        self.rescue();
        if self.count_panic() >= MAX_PANICS {
            return self.give_up();
        }
        self.push(Step::Event(Event::Exec(ExecEvent::InternalError)));
    }

    /// Окна больше нет: правки - в каталог восстановления, выход.
    pub fn handle_window_lost(&mut self) {
        self.begin();
        self.rescue();
        self.give_up();
    }

    /// Просьбы к окну с прошлого раза.
    pub fn take_window_ops(&mut self) -> Vec<WindowOp> {
        std::mem::take(&mut self.window_ops)
    }

    /// Работы, которые очереди работ готовы отдать.
    pub fn take_works(&mut self) -> Vec<RunnableWork> {
        self.works.take()
    }
}

/// Чтение снаружи: только опубликованное и нарисованное.
impl Exec {
    pub fn read<K: StoredView>(&self, id: &K::Id) -> Option<&K::Value> {
        self.views().read::<K>(id)
    }

    pub fn views(&self) -> ViewReader<'_> {
        ViewReader {
            published: &self.published,
            fonts: &self.fonts,
        }
    }

    /// Нарисованное области в каждом её месте, снизу вверх.
    pub fn drawn(&self, area: &AreaKey) -> impl Iterator<Item = &DrawList> {
        let of = move |(it, _): &&(AreaKey, DrawList)| it == area;

        self.frame.iter().filter(of).map(|(_, list)| list)
    }

    /// Нарисованное по порядку, снизу вверх.
    pub fn frame(&self) -> impl Iterator<Item = &DrawList> {
        self.frame.iter().map(|(_, list)| list)
    }

    /// Сколько кадров нарисовано.
    pub fn frame_count(&self) -> usize {
        self.frame_count
    }

    /// Движется ли что-то плавно: нужен кадр за кадром.
    pub fn is_animating(&self) -> bool {
        self.was_animating
    }

    /// Время последней обработки события.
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
        let views = ViewReader {
            published: &self.published,
            fonts: &self.fonts,
        };
        for (_, list) in &self.frame {
            (self.raster).draw(list, (views.style(), &self.fonts), pixels, size);
        }
    }

    pub fn cursor_icon(&self) -> CursorIcon {
        self.pointer.cursor_icon
    }

    /// Окно закрыто: просили выйти или было несколько паник подряд, и начатые записи кончились.
    pub fn should_close(&self) -> bool {
        (self.exit_requested || self.crashed) && !self.works.has_must_finish_work()
    }

    /// Выход - из-за нескольких паник подряд.
    pub fn has_crashed(&self) -> bool {
        self.crashed
    }

    /// Берёт ли исполнитель ввод.
    fn takes_input(&self) -> bool {
        !self.exit_requested && !self.crashed
    }
}

/// Обработка события.
impl Exec {
    fn begin(&mut self) {
        self.now = self.system.now();
    }

    /// Тишина, перепроверка наведения, значки работ, кадр; паника в них - сброс и кадр заново.
    fn finish(&mut self) {
        loop {
            self.run();
            self.hover();
            let indicators = self.works.indicators();
            self.publish(
                [],
                vec![(
                    ViewId::WorkIndicators(()),
                    ViewValue::WorkIndicators(indicators),
                )],
            );
            self.run();
            let dues: Vec<Deadline> = ComponentId::ALL
                .iter()
                .filter_map(|&component| self.component_deadline(component))
                .collect();
            let gliding = dues
                .iter()
                .any(|due| due.redraw == RedrawNeed::UntilDeadline);
            // Первая обработка события после плавного движения показывает конечное место.
            let moved = std::mem::replace(&mut self.was_animating, gliding) || gliding;
            let once = dues
                .iter()
                .filter(|due| due.redraw == RedrawNeed::AtDeadline);
            let next = once.map(|due| due.at).min();
            let came =
                std::mem::replace(&mut self.next_frame_at, next).is_some_and(|at| at <= self.now);
            if moved || came || self.painted_version != Some(self.published.version()) {
                self.paint();
            }
            if self.step_stack.is_empty() {
                return;
            }
        }
    }

    fn paint(&mut self) {
        self.painted_version = Some(self.published.version());
        self.frame_count += 1;
        self.fonts.next_frame();
        let layers = self
            .read::<view::Stack>(&())
            .map(|stack| area_stack::layers(&self.views(), stack, self.now));
        let mut frame = Vec::new();
        for (area, rect) in layers.unwrap_or_default() {
            let mut list = DrawList::default();
            let paint = AssertUnwindSafe(|| {
                let at = (&area, rect);
                panic_injection::call(area.component, ComponentCall::Paint, || {
                    self.components
                        .paint(at, self.now, &self.views(), &mut list);
                });
            });
            match catch_unwind(paint) {
                Ok(()) => frame.push((area, list)),
                Err(_) => {
                    self.reset_panicked(area.component, InterruptedDelivery::default());
                    self.painted_version = None;
                }
            }
        }
        self.frame = frame;
    }

    /// Что под точкой области, `None` - точка мимо; паника - компонент сброшен, ввод отменён.
    fn hit_test(&mut self, area: &AreaKey, at: Point) -> Result<Option<HitInfo>, OwnerPanicked> {
        let under = AssertUnwindSafe(|| {
            panic_injection::call(area.component, ComponentCall::HitTest, || {
                self.components.hit_test(area, at, self.now, &self.views())
            })
        });
        match catch_unwind(under) {
            Ok(under) => Ok(under),
            Err(_) => {
                self.reset_panicked(area.component, InterruptedDelivery::default());
                self.run();

                Err(OwnerPanicked)
            }
        }
    }

    fn component_deadline(&mut self, component: ComponentId) -> Option<Deadline> {
        let due = AssertUnwindSafe(|| {
            panic_injection::call(component, ComponentCall::NextDeadline, || {
                self.components
                    .next_deadline(component, self.now, &self.views())
            })
        });
        match catch_unwind(due) {
            Ok(due) => due,
            Err(_) => {
                self.reset_panicked(component, InterruptedDelivery::default());

                None
            }
        }
    }

    /// Шаг на стек; после нескольких паник подряд стек пуст и пуст остаётся.
    fn push(&mut self, step: Step) {
        if !self.crashed {
            self.step_stack.push(step);
        }
    }

    fn delivery_order(&self) -> Vec<ComponentId> {
        let mut parts = ComponentId::ALL.to_vec();
        if self.reverse_order {
            parts.reverse();
        }

        parts
    }

    /// Стек до тишины. Бесконечный цикл сообщений - то, что выше наименьшей высоты стека за вторую
    /// половину предела: ниже неё он не опускался.
    fn run(&mut self) {
        let (mut steps, mut floor) = (0, usize::MAX);
        while let Some(step) = self.step_stack.pop() {
            steps += 1;
            if steps > MAX_STEPS / 2 {
                floor = floor.min(self.step_stack.len());
            }
            if steps > MAX_STEPS {
                let mut circle = self.step_stack.split_off(floor);
                circle.push(step);
                (steps, floor) = (0, usize::MAX);
                self.break_message_loop(circle);
                continue;
            }
            self.step(step);
        }
    }

    fn step(&mut self, step: Step) {
        match step {
            Step::Msg(msg) => self.deliver(msg.recipient(), Delivery::Msg(msg)),
            Step::Event(event) => self.broadcast(|| Delivery::Event(&event), |_| true),
            Step::Changed(keys) => {
                let watched = |component| keys.iter().any(|key| component::watches(component, key));
                self.broadcast(|| Delivery::Changed(&keys), watched);
            }
            Step::ResendViews(component, keys) => self.deliver(component, Delivery::Changed(&keys)),
            Step::Input(area, input) => {
                #[cfg(test)]
                self.counts.inputs.push((area.clone(), input.clone()));
                self.deliver(area.component, Delivery::Input(&area.area, input));
            }
            Step::Focus { area, pointer } => self.set_focus(&area, pointer),
            Step::FileQuestionAnswered { key, choice } => {
                let area = view::AreaId::FileQuestion(key.clone());
                let component = key.0;
                self.deliver(
                    component,
                    Delivery::Input(&area, Input::FileQuestionAnswered { key, choice }),
                );
            }
            Step::Action(act, source, at) => self.route(act, source, at),
            Step::CapturePointer(component, grab) => self.capture_pointer(component, grab),
            Step::ReleasePointer(component) => self.pointer.release_component(component),
            Step::Window(op) => self.window_ops.push(op),
            Step::Copy(clip) => self.system.copy(clip),
            Step::Ask { id, msg } => {
                if self.works.is_question_open(id) {
                    self.push(Step::Msg(msg));
                }
            }
            Step::CachedAnswer { id, msg } => {
                if self.works.is_request_active(id) {
                    self.push(Step::Msg(msg));
                }
            }
            Step::PartialReply { id, msg } => {
                if self.works.is_question_open(id) {
                    self.push(Step::Msg(msg));
                }
            }
            Step::FinalReply { id, msg } => {
                if self.works.close_question(id) {
                    self.push(Step::Msg(msg));
                }
            }
            Step::Exit => self.exit_requested = true,
            Step::Project(root) => {
                self.publish([], vec![(ViewId::Project(()), ViewValue::Project(root))]);
            }
        }
    }

    /// Доставка одному: после неё - работа, публикация, шаги.
    fn deliver(&mut self, component: ComponentId, what: Delivery) {
        let mut out = Effects::new(self.last_number);
        let keys = what.view_ids(component);
        if self.call(component, what, &mut out) {
            return self.commit(out);
        }
        self.last_number = out.last_number;
        let opens = out.new_subscriptions();
        self.reset_panicked(
            component,
            InterruptedDelivery {
                view_ids: keys,
                new_subscriptions: opens,
            },
        );
    }

    /// Рассылка: все получатели читают опубликованное на её начало.
    fn broadcast<'e>(&mut self, what: impl Fn() -> Delivery<'e>, to: impl Fn(ComponentId) -> bool) {
        let (mut all, mut fallen) = (Effects::new(self.last_number), Vec::new());
        for component in self
            .delivery_order()
            .into_iter()
            .filter(|&component| to(component))
        {
            let mut out = Effects::new(all.last_number);
            let whole = self.call(component, what(), &mut out);
            all.last_number = out.last_number;
            if !whole {
                let (keys, opens) = (what().view_ids(component), out.new_subscriptions());
                fallen.push((
                    component,
                    InterruptedDelivery {
                        view_ids: keys,
                        new_subscriptions: opens,
                    },
                ));
                continue;
            }
            all.touched_views.append(&mut out.touched_views);
            all.works.append(&mut out.works);
            all.steps.append(&mut out.steps);
        }
        self.commit(all);
        for (component, torn) in fallen {
            self.reset_panicked(component, torn);
        }
    }

    /// Вызов доставки; `false` - паника.
    fn call(&mut self, component: ComponentId, what: Delivery, out: &mut Effects) -> bool {
        let point = what.component_call();
        #[cfg(test)]
        {
            *self.counts.deliveries.entry(component).or_default() += 1;
        }
        let views = ViewReader {
            published: &self.published,
            fonts: &self.fonts,
        };
        let deliver = || {
            self.components
                .deliver(component, what, (self.now, views), out)
        };
        let deliver = AssertUnwindSafe(|| match point {
            Some(point) => panic_injection::call(component, point, deliver),
            None => deliver(),
        });

        catch_unwind(deliver).is_ok()
    }

    /// Заказанное - очередям работ сразу, затем публикация; сменившееся - наблюдателям, за ним
    /// шаги.
    fn commit(&mut self, out: Effects) {
        self.last_number = out.last_number;
        self.submit_works(out.works, out.steps);
        self.publish(out.touched_views, Vec::new());
    }

    /// Заказанное - очередям работ, шаги - на стек.
    fn submit_works(&mut self, works: impl IntoIterator<Item = WorkOp>, mut steps: Vec<Step>) {
        for op in works {
            self.works.apply(op, &*self.system, &mut steps);
        }
        self.works
            .close_dropped_subscriptions(&*self.system, &mut steps);
        for step in steps.into_iter().rev() {
            self.push(step);
        }
    }

    /// Компонент запаниковал: сброс и публикация всего его, правки в каталог восстановления; затем
    /// его запросы и вопросы отменены, подписки открыты по живым `Subscription`, `changed` по
    /// живому и прерванному.
    fn reset_panicked(&mut self, component: ComponentId, torn: InterruptedDelivery) {
        if self.crashed {
            return;
        }
        self.pointer.release_component(component);
        let panics = self.count_panic();
        let mut out = Effects::new(self.last_number);
        let mut whole = panics <= MAX_PANICS && self.call(component, Delivery::Reset, &mut out);
        self.last_number = out.last_number;
        let below = self.step_stack.len();
        if whole {
            self.components
                .view_ids(component, &mut |key| _ = out.touched_views.insert(key));
            out.touched_views
                .extend(self.published.published_by(component));
            self.publish(std::mem::take(&mut out.touched_views), Vec::new());
            whole = !self.crashed;
        }
        self.rescue();
        if panics >= MAX_PANICS || !whole {
            return self.give_up();
        }
        // Сменившееся при публикации наблюдатели получают раньше остального.
        let changed = self.step_stack.split_off(below);
        self.push(Step::Event(Event::Exec(ExecEvent::ComponentPanicked(
            component,
        ))));
        for step in self.works.cancel_all_of(component, &*self.system) {
            self.push(step);
        }
        self.resend_views(component, torn.view_ids);
        let opens = torn.new_subscriptions.into_iter().map(WorkOp::Subscribe);
        self.submit_works(opens.chain(out.works), out.steps);
        self.step_stack.extend(changed);
    }

    /// `changed` компоненту по живым видам и по `torn`.
    fn resend_views(&mut self, component: ComponentId, torn: Vec<ViewId>) {
        let mut keys = torn;
        for &view_type in ViewTypeId::ALL {
            keys.extend(self.published.all(view_type));
        }
        keys.retain(|key| component::watches(component, key));
        keys.sort();
        keys.dedup();
        if !keys.is_empty() {
            self.push(Step::ResendViews(component, keys));
        }
    }

    /// Бесконечный цикл сообщений прерван: счёт - как у паники, всем - `changed` по живому и по
    /// брошенному.
    fn break_message_loop(&mut self, circle: Vec<Step>) {
        self.rescue();
        if self.count_panic() >= MAX_PANICS {
            return self.give_up();
        }
        self.push(Step::Event(Event::Exec(ExecEvent::InternalError)));
        let keys = circle.into_iter().flat_map(|step| match step {
            Step::Changed(keys) | Step::ResendViews(_, keys) => keys,
            _ => Vec::new(),
        });
        let torn: Vec<ViewId> = keys.collect();
        for component in self.delivery_order().into_iter().rev() {
            self.resend_views(component, torn.clone());
        }
    }

    /// Которая это паника за `PANIC_WINDOW`, чьи бы они ни были.
    fn count_panic(&mut self) -> usize {
        self.recent_panics
            .retain(|at| self.now - *at < PANIC_WINDOW);
        self.recent_panics.push(self.now);

        self.recent_panics.len()
    }

    /// Правленые тексты - в каталог восстановления, по последнему опубликованному.
    fn rescue(&self) {
        let Some(root) = self.read::<view::Project>(&()) else {
            return;
        };
        for text in crate::registry::edited(&self.views()) {
            self.system.rescue(root, text);
        }
    }

    /// Несколько паник подряд или паника при сбросе: выход, стек не исполняется.
    fn give_up(&mut self) {
        self.step_stack.clear();
        self.crashed = true;
    }
}

/// Место области `area`.
pub fn place_of(exec: &Exec, area: &AreaKey) -> Option<Rect> {
    exec.views()
        .place(area)
        .map(|(_, place)| place.at(exec.now))
}

#[cfg(test)]
impl Exec {
    /// Вкладки: файл и открытие, за которым вкладка следует.
    pub fn tabs(&self) -> Vec<(PathBuf, u64)> {
        self.components.tabs()
    }

    /// Вкладки левой и правой панели по порядку.
    pub fn rows(&self) -> [Vec<PathBuf>; 2] {
        self.components.rows()
    }

    /// Компонент запаниковал в покое.
    pub fn panic_component(&mut self, component: ComponentId) {
        self.begin();
        self.reset_panicked(component, InterruptedDelivery::default());
        self.finish();
    }

    /// Открытые у исполнителя подписки.
    pub fn subscriptions(&self) -> Vec<work::SubscriptionId> {
        self.works.subscriptions()
    }

    /// Ближайший срок компонентов и указателя, кадры плавного движения не в счёт.
    pub fn next_deadline(&mut self) -> Option<Instant> {
        let pointing = self.pointer.next_deadline();
        let due: Vec<Deadline> = ComponentId::ALL
            .iter()
            .filter_map(|&component| self.component_deadline(component))
            .collect();

        due.into_iter().map(|due| due.at).chain(pointing).min()
    }

    /// Каждый компонент ещё раз получает `changed` по всем живым видам; `true` -
    /// опубликованное не сменилось.
    pub fn resend_changes_nothing(&mut self, parts: &[ComponentId]) -> bool {
        let before = self.published.version();
        self.begin();
        for &component in parts {
            self.resend_views(component, Vec::new());
            self.run();
        }

        self.published.version() == before
    }
}
