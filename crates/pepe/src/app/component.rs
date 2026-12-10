//! Компоненты приложения: трейт компонента, окружение доставки `Cx`, эффекты обработчика `Fx`,
//! граница паник одного компонента (`Slot`) и исполнитель: стек в глубину, атомарная рассылка
//! фактов, сроки, сброс и повтор после паники (plan.md 3.6, 3.10).

use std::{
    convert::Infallible,
    fmt::{self, Debug},
    marker::PhantomData,
    ops::{Deref, DerefMut},
    time::Instant,
};

use pepe_ui::paint::Painter;
use softbuffer::Surface;
use winit::{event_loop::OwnedDisplayHandle, window::Window};

use super::ask::{Message, Ticket};
pub(crate) use super::effect::Fx;
use super::effect::{Audience, Effect, Fact};
use super::{App, Msg, Part, Parts, measure::Measure};

/// Подсистема со своим состоянием. Чужого состояния не видит: другим пишет эффектами `Fx`,
/// кадр читает её узкие методы.
pub(crate) trait Component: Debug + Sized + 'static {
    const PART: Part;
    type Msg: Message;
    /// Что отвечает спросившему; не отвечает - `Never`.
    type Answer: Debug + Send + 'static;
    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx, fx: &mut Fx<Self>);
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx, fx: &mut Fx<Self>);
    /// Ближайший срок и его имя.
    fn next_deadline(&self) -> Option<(Instant, &'static str)>;
    fn on_deadline(&mut self, now: Instant, cx: &mut Cx, fx: &mut Fx<Self>);
    /// Свои активные слои ввода; порядок слоёв задаёт `Keymap`.
    #[expect(dead_code, reason = "слои читает Keymap (Т20а)")]
    fn layers(&self) -> Layers;
    /// Держит билет к `part` без последнего ответа.
    fn waits_on(&self, part: Part) -> bool;
    /// Обработчик запаниковал: долговечное остаётся, переходное (билеты, протяжки, вопросы,
    /// сроки) сбрасывается. Эффектов нет.
    fn reset_after_panic(&mut self);
    /// Факты своего состояния для повтора после сброса; не владелец таких фактов - ничего.
    fn replay(&self, fx: &mut Fx<Self>);
}

/// Компонент из списка `components!`: его сообщения и ответы в общих перечислениях.
pub(crate) trait Listed: Component {
    fn msg(msg: Self::Msg) -> Msg;
    fn answer(answer: Self::Answer) -> super::Answer;
}

/// Слой ввода компонента (plan.md 3.11).
#[expect(dead_code, reason = "слои читает Keymap (Т20а)")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layer {
    Drag,
    KeysRecording,
    Modal,
    Permit,
    Menu,
    Completion,
    Question,
    Keys,
    Setup,
    Prompt,
    PromptList,
    Peek,
    Search,
    Signature,
    Overloads,
    Carets,
    Opening,
    Welcome,
    Tree,
    Viewer,
    Editor,
}

/// Набор активных слоёв.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Layers(u32);

#[cfg_attr(not(test), expect(dead_code, reason = "слои читает Keymap (Т20а)"))]
impl Layers {
    pub(crate) fn with(self, layer: Layer) -> Layers {
        Layers(self.0 | 1 << layer as u32)
    }

    pub(crate) fn has(self, layer: Layer) -> bool {
        self.0 & 1 << layer as u32 != 0
    }
}

/// Окно: размер в пикселях, масштаб, развёрнуто ли.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Screen {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) factor: f64,
    pub(crate) maximized: bool,
}

/// Окружение одной доставки: снимок один на сообщение, срок или рассылку факта.
pub(crate) struct Cx<'a> {
    pub(crate) now: Instant,
    #[expect(dead_code, reason = "окно читают Layout (Т17а) и Mouse")]
    pub(crate) screen: Screen,
    #[expect(dead_code, reason = "мерку читают Panes, Mouse, Viewers")]
    pub(crate) measure: Measure<'a>,
}

/// Сообщений нет: вход компонента - пока только маршрутизатор `App`.
pub(crate) struct Silent<C>(Infallible, PhantomData<fn() -> C>);

impl<C> Silent<C> {
    pub(crate) fn never(self) -> ! {
        match self.0 {}
    }
}

impl<C> Debug for Silent<C> {
    fn fmt(&self, _: &mut fmt::Formatter) -> fmt::Result {
        match self.0 {}
    }
}

impl<C: 'static> Message for Silent<C> {
    fn answered(_: Ticket, _: super::Answer) -> Option<Self> {
        None
    }
}

/// Шаг стека исполнителя.
pub(crate) enum Step {
    Effect(Effect),
    /// Мост: временный `&mut App` к участнику, чья задача позже (К16).
    Legacy(
        #[expect(dead_code, reason = "имя моста - запись трассы (Т1е)")] &'static str,
        Box<dyn FnOnce(&mut App)>,
    ),
    /// Повтор фактов состояния после `Reset` упавшего.
    Replay(Part),
}

/// Компонент в списке `Parts`: граница паник его доставок и номер последнего его билета.
pub(crate) struct Slot<C> {
    component: C,
    tickets: u64,
}

impl<C> Deref for Slot<C> {
    type Target = C;

    fn deref(&self) -> &C {
        &self.component
    }
}

impl<C> DerefMut for Slot<C> {
    fn deref_mut(&mut self) -> &mut C {
        &mut self.component
    }
}

/// Упавший в обработчике; `reset` - сброс прошёл без паники.
pub(crate) struct Fallen {
    part: Part,
    reset: bool,
}

impl<C: Listed> Slot<C> {
    pub(crate) fn new(component: C) -> Self {
        Slot {
            component,
            tickets: 0,
        }
    }

    /// Работа `work` под границей паник: итог и шаги либо, после паники, сброшенный компонент.
    pub(crate) fn attempt<R>(
        &mut self,
        work: impl FnOnce(&mut C, &mut Fx<C>) -> R,
    ) -> Result<(R, Vec<Step>), Fallen> {
        let mut fx = Fx::new(self.tickets);
        let done = crate::infra::guard::catch(|| work(&mut self.component, &mut fx));
        self.tickets = fx.tickets;
        match done {
            Some(done) => Ok((done, fx.steps)),
            None => Err(Fallen {
                part: C::PART,
                reset: crate::infra::guard::catch(|| self.component.reset_after_panic()).is_some(),
            }),
        }
    }
}

/// Компонент без своего типа: обход списка `Parts` (факты, сроки, сброс, повтор).
pub(crate) trait AnyPart {
    fn part(&self) -> Part;
    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx) -> Result<Vec<Step>, Fallen>;
    fn next_deadline(&self) -> Option<(Instant, &'static str)>;
    fn on_deadline(&mut self, cx: &mut Cx) -> Result<Vec<Step>, Fallen>;
    fn waits_on(&self, part: Part) -> bool;
    /// Факты повтора; `None` - `replay` запаниковал.
    fn replay(&mut self) -> Option<Vec<Step>>;
}

impl<C: Listed> AnyPart for Slot<C> {
    fn part(&self) -> Part {
        C::PART
    }

    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx) -> Result<Vec<Step>, Fallen> {
        self.attempt(|component, fx| component.on_fact(fact, cx, fx))
            .map(|((), steps)| steps)
    }

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.component.next_deadline()
    }

    fn on_deadline(&mut self, cx: &mut Cx) -> Result<Vec<Step>, Fallen> {
        let now = cx.now;
        self.attempt(|component, fx| component.on_deadline(now, cx, fx))
            .map(|((), steps)| steps)
    }

    fn waits_on(&self, part: Part) -> bool {
        self.component.waits_on(part)
    }

    fn replay(&mut self) -> Option<Vec<Step>> {
        let mut fx = Fx::<C>::new(self.tickets);
        let done = crate::infra::guard::catch(|| self.component.replay(&mut fx));
        self.tickets = fx.tickets;

        done.map(|()| fx.steps)
    }
}

/// Окружение доставки: снимок окна и мерка прошлого кадра.
fn cx<'a>(
    surface: &Option<Surface<OwnedDisplayHandle, Window>>,
    painter: &'a mut Painter,
) -> Cx<'a> {
    let screen = surface.as_ref().map_or_else(Screen::default, |surface| {
        let window = surface.window();
        let size = window.inner_size();
        Screen {
            width: size.width,
            height: size.height,
            factor: window.scale_factor(),
            maximized: window.is_maximized(),
        }
    });

    Cx {
        now: Instant::now(),
        screen,
        measure: Measure(painter),
    }
}

/// Работа маршрутизатора над компонентом `app.field` под его границей паник: замыкание `work`
/// получает компонент и эффекты; итог - `Some` итога, `None` - паника, компонент сброшен.
macro_rules! command {
    ($app:ident . $field:ident, $work:expr) => {
        $app.command(|parts| &mut parts.$field, $work)
    };
}
pub(crate) use command;

impl App {
    /// Сообщение адресату и всё, что оно вызвало, по цепочке.
    pub(crate) fn send(&mut self, msg: impl Into<Msg>) {
        self.run(vec![Step::Effect(Effect::To(msg.into()))]);
    }

    /// Работа маршрутизатора `work` над компонентом, которого выбирает `pick`, и её следствия.
    pub(crate) fn within<C: Listed>(
        &mut self,
        pick: fn(&mut Parts) -> &mut Slot<C>,
        work: impl FnOnce(&mut C, &mut Fx<C>),
    ) {
        self.command(pick, work);
    }

    /// То же, с итогом: `None` - работа запаниковала и компонент сброшен.
    pub(crate) fn command<C: Listed, R>(
        &mut self,
        pick: fn(&mut Parts) -> &mut Slot<C>,
        work: impl FnOnce(&mut C, &mut Fx<C>) -> R,
    ) -> Option<R> {
        let done = pick(&mut self.parts).attempt(work);
        let (result, steps) = match done {
            Ok((result, steps)) => (Some(result), steps),
            Err(fallen) => (None, self.fell(vec![fallen])),
        };
        self.run(steps);

        result
    }

    /// Исполняет шаги стеком в глубину: шаги обработчика - в порядке записи, следствия шага -
    /// до следующего. Сверх предела `Fuse::spend` - паника события.
    pub(crate) fn run(&mut self, steps: Vec<Step>) {
        let mut stack: Vec<Step> = steps.into_iter().rev().collect();
        while let Some(step) = stack.pop() {
            assert!(self.fuse.spend(), "цикл эффектов за событие");
            let next = match step {
                Step::Effect(Effect::To(msg)) => {
                    let mut cx = cx(&self.surface, &mut self.painter);
                    match self.parts.deliver(msg, &mut cx) {
                        Ok(steps) => steps,
                        Err(fallen) => self.fell(vec![fallen]),
                    }
                }
                Step::Effect(Effect::Fact(fact, audience)) => self.broadcast(&fact, audience),
                Step::Effect(effect) => self.execute(effect),
                Step::Legacy(_, bridge) => {
                    bridge(self);
                    Vec::new()
                }
                Step::Replay(part) => self.replay(part),
            };
            stack.extend(next.into_iter().rev());
        }
    }

    /// Атомарная рассылка: все получатели видят факт с одним снимком `Cx`, их шаги копятся
    /// отдельно; упавшие сбрасываются до следствий остальных.
    fn broadcast(&mut self, fact: &Fact, audience: Audience) -> Vec<Step> {
        let mut cx = cx(&self.surface, &mut self.painter);
        let (mut steps, mut fallen) = (Vec::new(), Vec::new());
        for part in self.parts.all() {
            if matches!(audience, Audience::Only(only) if only != part.part()) {
                continue;
            }
            match part.on_fact(fact, &mut cx) {
                Ok(own) => steps.extend(own),
                Err(down) => fallen.push(down),
            }
            if let Fact::Reset(reset) = fact
                && part.waits_on(*reset)
            {
                log!("{:?} ждёт ответа от сброшенного {reset:?}", part.part());
                debug_assert!(false, "билет к сброшенному не забыт");
            }
        }
        let mut out = self.fell(fallen);
        out.extend(steps);

        out
    }

    /// Упавшие уже сброшены: рассылка `Reset` и повтор состояния - в порядке `Part`, до
    /// остатка стека. Сброс с паникой - выход с аварийным сохранением.
    pub(super) fn fell(&mut self, mut fallen: Vec<Fallen>) -> Vec<Step> {
        fallen.sort_by_key(|down| down.part);
        let mut steps = Vec::new();
        for down in fallen {
            log!("компонент {:?} запаниковал и сброшен", down.part);
            if !down.reset {
                log!("сброс компонента запаниковал: выход");
                crate::infra::guard::catch(|| self.rescue());
                self.fuse.fail(crate::infra::guard::NOTICE.into());
                return Vec::new();
            }
            crate::infra::guard::catch(|| self.rescue());
            // Ошибка череды завершает цикл событий на выходе из его точки входа.
            if self.fuse.panicked(Instant::now()) {
                return Vec::new();
            }
            self.fail(crate::infra::guard::NOTICE.into());
            steps.push(Step::Effect(Effect::Fact(
                Fact::Reset(down.part),
                Audience::All,
            )));
            steps.push(Step::Replay(down.part));
        }

        steps
    }

    /// Повтор после сброса `fallen`: упал владелец - его факты состояния всем, упал держатель
    /// - факты всех владельцев только ему.
    fn replay(&mut self, fallen: Part) -> Vec<Step> {
        let mut steps = Vec::new();
        let mut gave_up = false;
        for part in self.parts.all() {
            let owner = part.part();
            let Some(own) = part.replay() else {
                gave_up = true;
                break;
            };
            let audience = if owner == fallen {
                Audience::All
            } else {
                Audience::Only(fallen)
            };
            steps.extend(own.into_iter().filter_map(|step| match step {
                Step::Effect(Effect::Fact(fact, _)) => {
                    Some(Step::Effect(Effect::Fact(fact, audience)))
                }
                _ => None,
            }));
        }
        if gave_up {
            log!("повтор состояния запаниковал: выход");
            crate::infra::guard::catch(|| self.rescue());
            self.fuse.fail(crate::infra::guard::NOTICE.into());
            return Vec::new();
        }

        steps
    }

    /// Планировщик сроков: наступившие сроки срабатывают по порядку `Part`, каждый под своей
    /// границей паник, со своими следствиями; возвращает ближайший оставшийся.
    pub(crate) fn deadlines(&mut self, now: Instant) -> Option<Instant> {
        let due: Vec<Part> = (self.parts.all().into_iter())
            .filter(|part| part.next_deadline().is_some_and(|(at, _)| at <= now))
            .map(|part| part.part())
            .collect();
        for part in due {
            let mut cx = cx(&self.surface, &mut self.painter);
            cx.now = now;
            let steps = match self.parts.get(part).on_deadline(&mut cx) {
                Ok(steps) => steps,
                Err(fallen) => self.fell(vec![fallen]),
            };
            self.run(steps);
        }

        (self.parts.all().into_iter())
            .filter_map(|part| part.next_deadline().map(|(at, _)| at))
            .min()
    }

    /// Текст вкладок с несохранёнными правками - в каталог восстановления проекта: в UI-потоке,
    /// сразу после паники.
    pub(crate) fn rescue(&mut self) {
        let Some(dir) = self.parts.session.rescue_dir() else {
            return;
        };
        let dirty = (self.parts.tabs).dirty_snapshots(|editor| editor.buffer().is_supported());
        for (snapshot, _) in dirty {
            let path = snapshot.path().display();
            match crate::project::rescue_files::write(&dir, snapshot.path(), &snapshot.text()) {
                Ok(()) => log!("правки сохранены для восстановления: {path}"),
                Err(error) => log!("правки {path} не сохранены: {error}"),
            }
        }
    }
}

/// `Msg`, `Answer`, `Fact`: только данные, переносимые между потоками.
const _: () = {
    fn data<T: Debug + Send + 'static>() {}
    let _ = data::<Msg>;
    let _ = data::<super::Answer>;
    let _ = data::<Fact>;
};

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::app::ask::{self, Pending};
    use crate::app::effect::{Keep, Reply};
    use crate::app::tests::{text, with_tab};
    use crate::app::{Event, Fx};
    use crate::chrome::{busy::Busy, busy::Work, status::BackgroundWork};
    use crate::editor::pointer::Mouse;

    fn fall_in_mouse(app: &mut App) {
        app.within(
            |parts| &mut parts.mouse,
            |mouse, fx| {
                mouse.start_panning();
                fx.redraw();
                panic!("сбой в обработчике");
            },
        );
    }

    #[test]
    fn panic_in_one_component_resets_it_and_leaves_the_others() {
        let (mut app, _events) = with_tab("a.rs", "fn main() {}");
        app.begin(BackgroundWork::Saving);
        fall_in_mouse(&mut app);
        // Запаниковавший компонент сброшен: картинку никто не тянет.
        assert!(app.parts.mouse.pan().is_none());
        // Остальные не тронуты.
        assert!(app.parts.busy.has(BackgroundWork::Saving));
        assert_eq!(text(&app), "fn main() {}");
        assert_eq!(app.parts.notice.text(), Some(crate::infra::guard::NOTICE));
        assert!(!app.fuse.tripped());
        // Работа идёт дальше: следующее сообщение обрабатывается.
        app.begin(BackgroundWork::Opening);
        assert!(app.parts.busy.has(BackgroundWork::Opening));
    }

    #[test]
    fn panicking_router_command_resets_only_its_component() {
        let (mut app, _events) = with_tab("a.rs", "fn main() {}");
        app.begin(BackgroundWork::Saving);
        let shown = app.parts.tabs.len();
        let done: Option<()> = command!(app.mouse, |mouse, fx| {
            mouse.start_panning();
            fx.redraw();
            assert!(shown == usize::MAX, "сбой в команде");
        });
        assert_eq!(done, None);
        assert!(app.parts.mouse.pan().is_none());
        assert!(app.parts.busy.has(BackgroundWork::Saving));
        assert_eq!(text(&app), "fn main() {}");
        // Команда без паники отдаёт свой итог.
        assert_eq!(command!(app.mouse, |mouse, _| mouse.pan()), Some(None));
    }

    #[test]
    fn third_component_panic_in_a_row_sets_the_exit_error() {
        let (mut app, _events) = with_tab("a.rs", "");
        for _ in 0..3 {
            fall_in_mouse(&mut app);
        }
        assert!(app.fuse.tripped());
    }

    fn redraws(count: usize) -> Vec<Step> {
        (0..count).map(|_| Step::Effect(Effect::Redraw)).collect()
    }

    #[test]
    fn endless_effect_chain_is_cut_as_an_event_panic() {
        let (mut app, _events) = with_tab("a.rs", "");
        // Предел - на событие: два события почти до предела проходят целиком.
        for _ in 0..2 {
            let mut done = false;
            assert!(app.boundary(|app| {
                app.run(redraws(9_000));
                done = true;
            }));
            assert!(done);
        }
        // Бесконечная цепочка обрывается паникой события; третья за 10 с - выход.
        for _ in 0..2 {
            assert!(app.boundary(|app| loop {
                app.run(redraws(1));
            }));
        }
        assert!(!app.fuse.tripped());
        assert!(!app.boundary(|app| loop {
            app.run(redraws(1));
        }));
        assert!(app.fuse.tripped());
    }

    #[test]
    fn due_deadline_fires_once_and_the_next_one_is_returned() {
        let (mut app, _events) = with_tab("a.rs", "");
        let now = Instant::now();
        app.parts.mouse.tip_due_by(Some(now));
        app.begin(BackgroundWork::Saving);
        let next = app.deadlines(now);
        assert!(next.is_some_and(|at| at > now));
        assert_eq!(app.deadlines(now), next);
    }

    #[test]
    fn effects_keep_their_order_and_tickets_are_new() {
        let (mut app, _events) = with_tab("a.rs", "");
        let mut fx = Fx::<Busy>::new(0);
        fx.to(Work::Start(BackgroundWork::Saving));
        fx.redraw();
        fx.fact(Fact::Reset(Part::Mouse));
        let (first, _) = fx.ask::<Mouse>();
        let (second, _) = fx.ask::<Mouse>();
        assert_ne!(first, second);
        fx.legacy("выход", |app| app.fuse.leave());
        assert_eq!(fx.by(), ask::by(Part::Busy));
        let kinds: Vec<&str> = (fx.steps.iter())
            .map(|step| match step {
                Step::Effect(Effect::To(Msg::Busy(Work::Start(_)))) => "to",
                Step::Effect(Effect::Redraw) => "redraw",
                Step::Effect(Effect::Fact(Fact::Reset(Part::Mouse), Audience::All)) => "reset",
                Step::Legacy(..) => "legacy",
                _ => "другое",
            })
            .collect();
        assert_eq!(kinds, ["to", "redraw", "reset", "legacy"]);
        app.run(fx.steps);
        assert!(app.fuse.leaving());
    }

    #[test]
    fn fallen_thread_answers_its_owner_once_with_lost() {
        let (mut app, events) = with_tab("a.rs", "");
        app.within(
            |parts| &mut parts.busy,
            |_, fx| {
                let lost = Work::Start(BackgroundWork::Saving);
                fx.background("проба отказа", || panic!("поток упал"), lost);
            },
        );
        let reply = events.recv_timeout(Duration::from_secs(10));
        let lost = Work::Start(BackgroundWork::Saving);
        assert!(matches!(reply, Ok(Event::Reply(Msg::Busy(work))) if work == lost));
        assert!(events.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn answered_thread_sends_no_lost_and_is_joined_on_exit() {
        let (mut app, events) = with_tab("a.rs", "");
        app.within(
            |parts| &mut parts.busy,
            |_, fx| {
                let job = |reply: Reply<Busy>| reply.last(Work::Set(BackgroundWork::Saving, true));
                let lost = Work::Start(BackgroundWork::Opening);
                fx.stream("проба ответа", job, lost, Keep::JoinOnExit);
            },
        );
        app.fuse.join_threads();
        let replies: Vec<Event> = events.try_iter().collect();
        let answer = Work::Set(BackgroundWork::Saving, true);
        assert!(matches!(&replies[..], [Event::Reply(Msg::Busy(work))] if *work == answer));
    }

    #[test]
    fn layers_are_a_set() {
        let layers = Layers::default().with(Layer::Modal).with(Layer::Editor);
        assert!(layers.has(Layer::Modal) && layers.has(Layer::Editor));
        assert!(!layers.has(Layer::Menu));
    }

    #[test]
    fn pending_forgets_tickets_to_the_reset_part() {
        let mut pending = Pending::default();
        let (to_mouse, _) = ask::ask::<Mouse>(Part::Busy, 1);
        let (to_busy, _) = ask::ask::<Busy>(Part::Mouse, 2);
        pending.wait(to_mouse, "мышь");
        pending.wait(to_busy, "работа");
        assert!(pending.waits_on(Part::Mouse) && pending.get(to_mouse) == Some(&"мышь"));
        pending.forget(Part::Mouse);
        assert!(!pending.waits_on(Part::Mouse) && pending.waits_on(Part::Busy));
        assert_eq!(pending.take(to_busy), Some("работа"));
        assert_eq!(pending.take(to_busy), None);
    }
}
