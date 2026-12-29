//! Исполнитель: принимает события, доставляет компонентам сообщения и ввод, публикует их виды,
//! раздаёт работы очередям, рисует кадр и сбрасывает компонент, который запаниковал.

mod area_stack;
mod ask;
mod component;
pub mod input;
pub mod panic_injection;
mod publish;
mod published;
#[cfg(any(test, feature = "measure"))]
pub mod screen;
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
    AfterExit, Component, ComponentId, Cx, Deadline, Event, ExecEvent, Msg, Never, RedrawNeed,
    UserInputKind, WindowOp,
};
pub use published::{
    AnyPublisher, CanBePublishedBy, Published, SinglePublisher, StoredView, TrackingReader, ViewId,
    ViewReader, ViewType, ViewTypeId, ViewValue,
};
pub(crate) use tracked::views_from_state;
pub use tracked::{ComputeView, TrackedMap, TrackedState, TrackedStore, TrackedValue, ViewSource};

use crate::system::System;
use area_stack::AreaStack;
use component::{Components, Delivery, Effects, InterruptedDelivery, Step};
use input::{CompositionState, CursorIcon, HitInfo, Input, Mods, PointerState};
#[cfg(test)]
use pepe_ui::draw::label_check::check_labels;
use pepe_ui::draw::{DrawList, FontDatabase, Fonts, FrameRaster, PixelRect};
use view::{AreaKey, Point, PointerTargetView, Rect, WindowView};
use work::{BackgroundMessage, FinishedWork, RunnableWork, WorkOp, Works};

/// Шагов стека за одно событие; больше - бесконечный цикл сообщений.
pub(crate) const MAX_STEPS: usize = 100_000;

/// После стольких паник за `PANIC_WINDOW` редактор закрывается.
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

/// Чем кончился вызов компонента.
#[derive(PartialEq)]
enum CallOutcome {
    Completed,
    Panicked,
}

pub struct Exec {
    system: Arc<dyn System>,
    fonts: Fonts,
    raster: FrameRaster,
    components: Components,
    published: Published,
    dependency_graph: publish::DependencyGraph,
    step_stack: Vec<Step>,
    area_stack: AreaStack,
    pointer: PointerState,
    composition: CompositionState,
    /// Просьбы к окну с прошлого `take_window_ops`.
    window_ops: Vec<WindowOp>,
    works: Works,
    background_messages: mpsc::Receiver<BackgroundMessage>,
    now: Instant,
    /// Последний выданный номер запроса, вопроса, подписки.
    last_number: u64,
    /// Когда паниковали за `PANIC_WINDOW`.
    recent_panics: Vec<Instant>,
    /// Редактор закрывается: ввода больше нет, а начатые работы доходят до конца. Значение - что
    /// сделать потом.
    exit_requested: Option<AfterExit>,
    /// После нескольких паник подряд шаги больше не исполняются.
    crashed: bool,
    /// Версия опубликованного, по которой нарисован кадр; `None` - кадр надо рисовать заново.
    painted_version: Option<u64>,
    /// В прошлой обработке события шла анимация.
    was_animating: bool,
    /// Когда нарисованное сменится само.
    next_frame_at: Option<Instant>,
    frame: Vec<(AreaKey, Arc<DrawList>)>,
    frame_count: usize,
    #[cfg(test)]
    pub counts: Counts,
    /// На нём сверяется с целым каждый кадр, нарисованный по частям.
    #[cfg(test)]
    screen: screen::Screen,
    /// Компоненты получают доставки в обратном порядке: так сценарии проверяют, что он ничего не меняет.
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
            &ViewId::RunningVersion(()),
            Some(ViewValue::RunningVersion(system.app_version())),
        );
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
            raster: FrameRaster::default(),
            components: Components::default(),
            published,
            dependency_graph: Default::default(),
            step_stack: Vec::new(),
            area_stack: AreaStack::default(),
            pointer: PointerState::default(),
            composition: CompositionState::default(),
            window_ops: Vec::new(),
            works: Works::new(sender),
            background_messages,
            now,
            last_number: 0,
            recent_panics: Vec::new(),
            exit_requested: None,
            crashed: false,
            painted_version: None,
            was_animating: false,
            next_frame_at: None,
            frame: Vec::new(),
            frame_count: 0,
            #[cfg(test)]
            counts: Counts::default(),
            #[cfg(test)]
            screen: screen::Screen::checked(),
            reverse_order,
        }
    }

    /// Публикует начальное состояние. Для наблюдателей все виды появляются.
    pub fn start(&mut self) {
        self.begin();
        self.push(Step::Changed(vec![ViewId::Window(()), ViewId::Project(())]));
        self.publish(self.all_view_ids(), Vec::new());
        self.finish();
    }

    /// Виды всех компонентов.
    fn all_view_ids(&self) -> Vec<ViewId> {
        let mut view_ids = Vec::new();
        for &component in ComponentId::ALL {
            self.components
                .view_ids(component, &mut |view_id| view_ids.push(view_id));
        }

        view_ids
    }

    /// Окно другое: размер, масштаб, развёрнутость, фокус.
    pub fn window(&mut self, window: WindowView) {
        self.begin();
        self.publish([], vec![(ViewId::Window(()), ViewValue::Window(window))]);
        self.finish();
    }

    /// Пришли шрифты системы: у символов, которых в своих нет, другая ширина.
    pub fn system_fonts(&mut self, font_database: &FontDatabase) {
        self.begin();
        self.fonts.system(font_database);
        self.painted_version = None;
        self.raster.forget();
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
    pub fn work_finished(&mut self, finished: FinishedWork) {
        self.begin();
        if let Some(msg) = self.works.finish_work(finished, &*self.system) {
            self.push(Step::Msg(msg));
        }
        self.finish();
    }

    /// Берёт одно значение подписки или ответ процесса, если они пришли; возвращает, было ли что
    /// взять.
    pub fn receive_background(&mut self) -> bool {
        let Ok(message) = self.background_messages.try_recv() else {
            return false;
        };
        self.begin();
        if let Some(msg) = self.works.accept_background(message) {
            self.push(Step::Msg(msg));
        }
        self.finish();

        true
    }

    /// Будит компоненты, чей срок наступил, и рисует следующий кадр анимации.
    pub fn wake(&mut self) {
        self.begin();
        self.autoscroll_step();
        for component in self.delivery_order() {
            if !self.crashed
                && self
                    .component_deadline(component)
                    .is_some_and(|deadline| deadline.at <= self.now)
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

    /// Когда проснуться, не считая сроков компонента `excluded`.
    pub fn sleep_until_except(&mut self, excluded: Option<ComponentId>) -> Option<Instant> {
        let now = self.now;
        loop {
            let pointer_deadline = self.pointer.next_deadline();
            let components = ComponentId::ALL
                .iter()
                .filter(|&&component| Some(component) != excluded);
            let deadlines: Vec<Deadline> = components
                .filter_map(|&component| self.component_deadline(component))
                .collect();
            let wake_at = deadlines
                .into_iter()
                .map(|deadline| match deadline.redraw {
                    RedrawNeed::UntilDeadline => now,
                    RedrawNeed::AtDeadline | RedrawNeed::Nothing => deadline.at,
                })
                .chain(pointer_deadline)
                .min();
            if self.step_stack.is_empty() {
                return wake_at;
            }
            self.finish();
        }
    }

    /// Запаниковал код вне компонентов: правки пишутся в каталог восстановления, а после нескольких
    /// паник подряд редактор закрывается.
    pub fn handle_internal_panic(&mut self) {
        self.begin();
        self.rescue();
        if self.count_panic() >= MAX_PANICS {
            return self.give_up();
        }
        self.push(Step::Event(Event::Exec(ExecEvent::InternalError)));
    }

    /// Окна больше нет: правки пишутся в каталог восстановления, и редактор закрывается.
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
        let is_same_area = move |(painted, _): &&(AreaKey, Arc<DrawList>)| painted == area;

        (self.frame.iter().filter(is_same_area)).map(|(_, list)| &**list)
    }

    /// Нарисованное по порядку, снизу вверх.
    pub fn frame(&self) -> impl Iterator<Item = &DrawList> {
        self.frame.iter().map(|(_, list)| &**list)
    }

    /// Сколько кадров нарисовано.
    pub fn frame_count(&self) -> usize {
        self.frame_count
    }

    /// Идёт ли анимация: пока она идёт, кадры нужны один за другим.
    pub fn is_animating(&self) -> bool {
        self.was_animating
    }

    /// Время последней обработки события.
    pub fn now(&self) -> Instant {
        self.now
    }

    /// Рисует кадр в точки 0x00RRGGBB окна размером `size`, в которых лежит кадр, показанный `age`
    /// кадров назад; ноль - там не кадр. Заново рисуется только изменившееся. Возвращает, чем этот
    /// кадр отличается от нарисованного прошлым вызовом.
    pub fn redraw(
        &mut self,
        pixels: &mut [u32],
        size: (usize, usize),
        age: usize,
    ) -> Vec<PixelRect> {
        // Прежних точек не видно, потому что корень окна закрашивает каждую. Без корня они
        // стираются, и кадр рисуется целиком.
        let has_root = self.has_root();
        if !has_root {
            pixels.fill(0);
            self.raster.forget();
        }
        let lists = self.frame.iter().map(|(_, list)| Arc::clone(list));
        let views = ViewReader {
            published: &self.published,
            fonts: &self.fonts,
        };
        let look = (views.style(), &self.fonts);
        let damage = (self.raster).redraw(lists.collect(), look, pixels, size, age);
        if !has_root {
            self.raster.forget();
        }

        damage
    }

    /// Рисует кадр целиком, ничего не пропуская: с ним сверяется нарисованное по частям.
    #[cfg(any(test, feature = "measure"))]
    pub fn raster(&mut self, pixels: &mut [u32], size: (usize, usize)) {
        if !self.has_root() {
            pixels.fill(0);
        }
        let views = ViewReader {
            published: &self.published,
            fonts: &self.fonts,
        };
        let lists = self.frame.iter().map(|(_, list)| &**list);
        (self.raster).draw_whole(lists, (views.style(), &self.fonts), pixels, size);
    }

    fn has_root(&self) -> bool {
        let bottom = self.frame.first();

        bottom.is_some_and(|(area, _)| *area == view::ROOT)
    }

    pub fn cursor_icon(&self) -> CursorIcon {
        self.pointer.cursor_icon
    }

    /// Окно закрыто: просили выйти или было несколько паник подряд, и начатые записи кончились.
    pub fn should_close(&self) -> bool {
        (self.exit_requested.is_some() || self.crashed) && !self.works.has_must_finish_work()
    }

    /// Запустить ли после закрытия окна установленную версию. После нескольких паник подряд редактор
    /// не перезапускается.
    pub fn should_restart(&self) -> bool {
        self.exit_requested == Some(AfterExit::Restart) && !self.crashed
    }

    /// Выход - из-за нескольких паник подряд.
    pub fn has_crashed(&self) -> bool {
        self.crashed
    }

    fn takes_input(&self) -> bool {
        self.exit_requested.is_none() && !self.crashed
    }
}

/// Обработка события.
impl Exec {
    fn begin(&mut self) {
        self.now = self.system.now();
    }

    /// Доводит событие до конца: исполняет стек шагов, заново определяет, что под указателем,
    /// публикует значки идущих работ и рисует кадр, если показанный устарел. Компонент, который при
    /// этом запаниковал, оставляет на стеке шаги своего сброса, и всё повторяется. Повторяется оно и
    /// тогда, когда в новом кадре под указателем стоит другая обрезанная надпись.
    fn finish(&mut self) {
        let mut has_followed_label = false;
        loop {
            self.run();
            self.drop_lost_composition();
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
            let deadlines: Vec<Deadline> = ComponentId::ALL
                .iter()
                .filter_map(|&component| self.component_deadline(component))
                .collect();
            let is_animating = deadlines
                .iter()
                .any(|deadline| deadline.redraw == RedrawNeed::UntilDeadline);
            let was_animating = std::mem::replace(&mut self.was_animating, is_animating);
            let next_frame_at = deadlines
                .iter()
                .filter(|deadline| deadline.redraw == RedrawNeed::AtDeadline)
                .map(|deadline| deadline.at)
                .min();
            let is_frame_due = std::mem::replace(&mut self.next_frame_at, next_frame_at)
                .is_some_and(|at| at <= self.now);
            let is_outdated = self.painted_version != Some(self.published.version());
            // После конца анимации нужен ещё один кадр: он показывает конечное место.
            if is_animating || was_animating || is_frame_due || is_outdated {
                self.paint();
            }
            // Под неподвижный указатель приехала другая надпись: подсказка нужна уже о ней.
            if self.step_stack.is_empty() {
                if has_followed_label || !self.is_cut_label_outdated() {
                    return;
                }
                has_followed_label = true;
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
        let (mut frame, mut reset_components) = (Vec::new(), Vec::new());
        for (area, rect) in layers.unwrap_or_default() {
            // Сброшенный компонент рисует следующий кадр: в этом он запаниковал бы ещё раз.
            if reset_components.contains(&area.component) {
                continue;
            }
            let mut list = DrawList::default();
            let paint = AssertUnwindSafe(|| {
                panic_injection::call(area.component, ComponentCall::Paint, || {
                    self.components
                        .paint((&area, rect), self.now, &self.views(), &mut list);
                });
            });
            match catch_unwind(paint) {
                Ok(()) => frame.push((area, Arc::new(list))),
                Err(_) => {
                    self.reset_panicked(area.component, InterruptedDelivery::default());
                    self.painted_version = None;
                    reset_components.push(area.component);
                }
            }
        }
        self.frame = frame;
        #[cfg(test)]
        self.show_on_screen();
    }

    /// Что в области `area` под точкой `at`; `None` - точка мимо. Если владелец области
    /// запаниковал, он сбрасывается, а ввод отменяется.
    fn hit_test(&mut self, area: &AreaKey, at: Point) -> Result<Option<HitInfo>, OwnerPanicked> {
        let hit_test = AssertUnwindSafe(|| {
            panic_injection::call(area.component, ComponentCall::HitTest, || {
                self.components.hit_test(area, at, self.now, &self.views())
            })
        });
        match catch_unwind(hit_test) {
            Ok(hit) => Ok(hit),
            Err(_) => {
                self.reset_panicked(area.component, InterruptedDelivery::default());
                self.run();

                Err(OwnerPanicked)
            }
        }
    }

    fn component_deadline(&mut self, component: ComponentId) -> Option<Deadline> {
        let next_deadline = AssertUnwindSafe(|| {
            panic_injection::call(component, ComponentCall::NextDeadline, || {
                self.components
                    .next_deadline(component, self.now, &self.views())
            })
        });
        match catch_unwind(next_deadline) {
            Ok(deadline) => deadline,
            Err(_) => {
                self.reset_panicked(component, InterruptedDelivery::default());

                None
            }
        }
    }

    /// Кладёт шаг на стек. После нескольких паник подряд стек пуст и больше не наполняется.
    fn push(&mut self, step: Step) {
        if !self.crashed {
            self.step_stack.push(step);
        }
    }

    fn delivery_order(&self) -> Vec<ComponentId> {
        let mut components = ComponentId::ALL.to_vec();
        if self.reverse_order {
            components.reverse();
        }

        components
    }

    /// Исполняет шаги, пока стек не опустеет. После `MAX_STEPS` шагов сообщения считаются
    /// зациклившимися. Цикл держит на стеке всё, что лежит выше наименьшей высоты стека за вторую
    /// половину предела: шаги под ней в нём не участвовали и остаются.
    fn run(&mut self) {
        let (mut step_count, mut lowest_height) = (0, usize::MAX);
        while let Some(step) = self.step_stack.pop() {
            step_count += 1;
            if step_count > MAX_STEPS / 2 {
                lowest_height = lowest_height.min(self.step_stack.len());
            }
            if step_count > MAX_STEPS {
                let mut looped_steps = self.step_stack.split_off(lowest_height);
                looped_steps.push(step);
                (step_count, lowest_height) = (0, usize::MAX);
                self.break_message_loop(looped_steps);
                continue;
            }
            self.step(step);
        }
    }

    fn step(&mut self, step: Step) {
        match step {
            Step::Msg(msg) => self.deliver(msg.recipient(), Delivery::Msg(msg)),
            Step::Event(event) => self.broadcast(|| Delivery::Event(&event), |_| true),
            Step::Changed(view_ids) => {
                let is_watching = |component| {
                    (view_ids.iter()).any(|view_id| component::watches(component, view_id))
                };
                self.broadcast(|| Delivery::Changed(&view_ids), is_watching);
            }
            Step::ResendViews(component, view_ids) => {
                self.deliver(component, Delivery::Changed(&view_ids))
            }
            Step::Input(area, input) => {
                #[cfg(test)]
                self.counts.inputs.push((area.clone(), input.clone()));
                self.deliver(area.component, Delivery::Input(&area.area, input));
            }
            Step::Focus { area, from_pointer } => self.set_focus(&area, from_pointer),
            Step::FileQuestionAnswered { key, choice } => {
                let area = view::AreaId::FileQuestion(key.clone());
                let component = key.0;
                self.deliver(
                    component,
                    Delivery::Input(&area, Input::FileQuestionAnswered { key, choice }),
                );
            }
            Step::Action(action, source, area) => self.route(action, source, area),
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
                if self.works.close_question(id).is_some() {
                    self.push(Step::Msg(msg));
                }
            }
            Step::Exit(after) => {
                self.exit_requested = Some(after);
                self.works.stop_on_exit();
            }
            Step::Project(root) => {
                self.publish([], vec![(ViewId::Project(()), ViewValue::Project(root))]);
            }
        }
    }

    /// Доставляет одному компоненту и исполняет то, что он заказал.
    fn deliver(&mut self, component: ComponentId, delivery: Delivery) {
        let mut effects = Effects::new(self.last_number);
        let view_ids = delivery.view_ids(component);
        if self.call(component, delivery, &mut effects) == CallOutcome::Completed {
            return self.commit(effects);
        }
        self.last_number = effects.last_number;
        let interrupted = InterruptedDelivery {
            view_ids,
            new_subscriptions: effects.new_subscriptions(),
        };
        self.reset_panicked(component, interrupted);
    }

    /// Доставляет всем, для кого `is_recipient`. Заказанное ими исполняется после всех: каждый
    /// получатель читает то, что было опубликовано до рассылки.
    fn broadcast<'e>(
        &mut self,
        make_delivery: impl Fn() -> Delivery<'e>,
        is_recipient: impl Fn(ComponentId) -> bool,
    ) {
        let (mut all_effects, mut panicked) = (Effects::new(self.last_number), Vec::new());
        for component in self
            .delivery_order()
            .into_iter()
            .filter(|&component| is_recipient(component))
        {
            let mut effects = Effects::new(all_effects.last_number);
            let outcome = self.call(component, make_delivery(), &mut effects);
            all_effects.last_number = effects.last_number;
            if outcome == CallOutcome::Panicked {
                let interrupted = InterruptedDelivery {
                    view_ids: make_delivery().view_ids(component),
                    new_subscriptions: effects.new_subscriptions(),
                };
                panicked.push((component, interrupted));
                continue;
            }
            all_effects.touched_views.append(&mut effects.touched_views);
            all_effects.works.append(&mut effects.works);
            all_effects.steps.append(&mut effects.steps);
        }
        self.commit(all_effects);
        for (component, interrupted) in panicked {
            self.reset_panicked(component, interrupted);
        }
    }

    fn call(
        &mut self,
        component: ComponentId,
        delivery: Delivery,
        effects: &mut Effects,
    ) -> CallOutcome {
        let component_call = delivery.component_call();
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
                .deliver(component, delivery, (self.now, views), effects)
        };
        let deliver_or_panic = AssertUnwindSafe(|| match component_call {
            Some(call) => panic_injection::call(component, call, deliver),
            None => deliver(),
        });

        match catch_unwind(deliver_or_panic) {
            Ok(()) => CallOutcome::Completed,
            Err(_) => CallOutcome::Panicked,
        }
    }

    /// Отдаёт заказанные работы очередям, кладёт шаги на стек и публикует изменённые виды.
    /// Наблюдатели узнают о видах раньше, чем исполнятся эти шаги.
    fn commit(&mut self, effects: Effects) {
        self.last_number = effects.last_number;
        self.submit_works(effects.works, effects.steps);
        // Рисунок области зависит и от того, чего нет в её видах: например, от набранного в поле.
        if effects.touched_views.iter().any(ViewId::is_drawn) {
            self.painted_version = None;
        }
        self.publish(effects.touched_views, Vec::new());
    }

    /// Отдаёт работы `works` очередям, а шаги `steps` кладёт на стек.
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

    /// Сбрасывает компонент, который запаниковал: публикует все его виды заново, пишет правки в
    /// каталог восстановления и отменяет его запросы и вопросы. Подписки, начатые прерванной
    /// доставкой `interrupted`, открываются, а `changed` приходит компоненту по всем живым видам и
    /// по тем, о которых она говорила. Паника при сбросе или несколько паник подряд закрывают
    /// редактор.
    fn reset_panicked(&mut self, component: ComponentId, interrupted: InterruptedDelivery) {
        if self.crashed {
            return;
        }
        self.pointer.release_component(component);
        let panic_count = self.count_panic();
        let mut effects = Effects::new(self.last_number);
        let mut is_reset = panic_count <= MAX_PANICS
            && self.call(component, Delivery::Reset, &mut effects) == CallOutcome::Completed;
        self.last_number = effects.last_number;
        let height_before_publish = self.step_stack.len();
        if is_reset {
            self.components.view_ids(component, &mut |view_id| {
                _ = effects.touched_views.insert(view_id)
            });
            effects
                .touched_views
                .extend(self.published.published_by(component));
            self.publish(std::mem::take(&mut effects.touched_views), Vec::new());
            is_reset = !self.crashed;
        }
        if panic_count >= MAX_PANICS || !is_reset {
            self.rescue();

            return self.give_up();
        }
        // О видах, сменившихся при публикации, наблюдатели узнают раньше всего остального.
        let publish_steps = self.step_stack.split_off(height_before_publish);
        self.rescue();
        self.push(Step::Event(Event::Exec(ExecEvent::ComponentPanicked(
            component,
        ))));
        for step in self.works.cancel_all_of(component, &*self.system) {
            self.push(step);
        }
        self.resend_views(component, interrupted.view_ids);
        let subscribe_works = (interrupted.new_subscriptions.into_iter()).map(WorkOp::Subscribe);
        self.submit_works(subscribe_works.chain(effects.works), effects.steps);
        self.step_stack.extend(publish_steps);
    }

    /// Доставит компоненту `changed` по всем опубликованным видам и по `lost_view_ids`, если он за
    /// ними следит.
    fn resend_views(&mut self, component: ComponentId, lost_view_ids: Vec<ViewId>) {
        let mut view_ids = lost_view_ids;
        for &view_type in ViewTypeId::ALL {
            view_ids.extend(self.published.all(view_type));
        }
        view_ids.retain(|view_id| component::watches(component, view_id));
        view_ids.sort();
        view_ids.dedup();
        if !view_ids.is_empty() {
            self.push(Step::ResendViews(component, view_ids));
        }
    }

    /// Прерывает бесконечный цикл сообщений: шаги `looped_steps` брошены. Цикл считается паникой, а
    /// все компоненты получают `changed` по опубликованным видам и по видам из брошенных шагов.
    fn break_message_loop(&mut self, looped_steps: Vec<Step>) {
        self.rescue();
        if self.count_panic() >= MAX_PANICS {
            return self.give_up();
        }
        self.push(Step::Event(Event::Exec(ExecEvent::InternalError)));
        let lost_view_ids: Vec<ViewId> = looped_steps
            .into_iter()
            .flat_map(|step| match step {
                Step::Changed(view_ids) | Step::ResendViews(_, view_ids) => view_ids,
                _ => Vec::new(),
            })
            .collect();
        for component in self.delivery_order().into_iter().rev() {
            self.resend_views(component, lost_view_ids.clone());
        }
    }

    /// Запоминает панику и возвращает, сколько их было за `PANIC_WINDOW` у всех компонентов.
    fn count_panic(&mut self) -> usize {
        self.recent_panics
            .retain(|at| self.now - *at < PANIC_WINDOW);
        self.recent_panics.push(self.now);

        self.recent_panics.len()
    }

    /// Пишет в каталог восстановления правленые тексты, какими они опубликованы последний раз. Об
    /// отказе узнаёт пользователь: правки не защищены.
    fn rescue(&mut self) {
        let Some(root) = self.read::<view::Project>(&()) else {
            return;
        };
        let results = crate::registry::edited(&self.views())
            .map(|text| (self.system).rescue(root, &text.snapshot, text.history.as_ref()))
            .collect::<Vec<_>>();
        if results.contains(&false) {
            self.push(Step::Event(Event::Exec(ExecEvent::RescueFailed)));
        }
    }

    /// Закрывает редактор: стек брошен, и новые шаги не принимаются.
    fn give_up(&mut self) {
        self.step_stack.clear();
        self.crashed = true;
        self.works.stop_on_exit();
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
    /// Показывает нарисованный кадр на экране в памяти: он сверит его с целым. Надписи кадра обязаны
    /// помещаться в свои места и не лежать друг на друге.
    pub fn show_on_screen(&mut self) {
        let Some(window) = self.read::<view::Window>(&()) else {
            return;
        };
        let size = (window.width as usize, window.height as usize);
        let mut screen = std::mem::take(&mut self.screen);
        screen.show(self, size);
        self.screen = screen;
        let faults = check_labels(self.frame(), size);
        assert!(faults.is_empty(), "надписи кадра: {faults:#?}");
    }

    /// Рисует кадр заново и показывает его: если ничего не менялось, он прежний.
    pub fn repaint(&mut self) {
        self.painted_version = None;
        self.finish();
    }

    /// Сколько было паник за `PANIC_WINDOW` до последней.
    pub fn recent_panic_count(&self) -> usize {
        self.recent_panics.len()
    }

    pub fn screen(&self) -> &screen::Screen {
        &self.screen
    }

    /// Файл каждой вкладки и номер открытия, к которому она относится.
    pub fn tabs(&self) -> Vec<(PathBuf, u64)> {
        self.components.tabs()
    }

    /// Вкладки каждой панели по порядку.
    pub fn rows(&self) -> Vec<Vec<PathBuf>> {
        self.components.rows()
    }

    /// Сбрасывает компонент так, будто он запаниковал между событиями.
    pub fn panic_component(&mut self, component: ComponentId) {
        self.begin();
        self.reset_panicked(component, InterruptedDelivery::default());
        self.finish();
    }

    /// Открытые у исполнителя подписки.
    pub fn subscriptions(&self) -> Vec<work::SubscriptionId> {
        self.works.subscriptions()
    }

    /// Ближайший срок компонентов и указателя без кадров анимации.
    pub fn next_deadline(&mut self) -> Option<Instant> {
        let pointer_deadline = self.pointer.next_deadline();
        let deadlines: Vec<Deadline> = ComponentId::ALL
            .iter()
            .filter_map(|&component| self.component_deadline(component))
            .collect();

        (deadlines.into_iter().map(|deadline| deadline.at))
            .chain(pointer_deadline)
            .min()
    }

    /// Повторяет компонентам `changed` по всем опубликованным видам и возвращает тех, чьё
    /// опубликованное от этого сменилось: известие, которое уже получали, ничего не меняет.
    pub fn changed_by_resend(&mut self, components: &[ComponentId]) -> Vec<ComponentId> {
        self.begin();
        let mut changed = Vec::new();
        for &component in components {
            let version_before = self.published.version();
            self.resend_views(component, Vec::new());
            self.run();
            if self.published.version() != version_before {
                changed.push(component);
            }
        }

        changed
    }
}
