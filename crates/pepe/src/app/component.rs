//! Компоненты приложения: трейт компонента, окружение доставки `Cx`, эффекты обработчика `Fx`,
//! граница паник одного компонента (`Slot`) и исполнитель: стек в глубину, атомарная рассылка
//! фактов, сроки, сброс и повтор после паники (plan.md 3.6, 3.10).

use std::{
    convert::Infallible,
    fmt::{self, Debug},
    marker::PhantomData,
    ops::{Deref, DerefMut},
    path::Path,
    sync::Arc,
    time::Instant,
};

use pepe_ui::paint::Painter;
use softbuffer::Surface;
use winit::{event_loop::OwnedDisplayHandle, window::Window};

use super::ask::{Message, Ticket};
pub(crate) use super::effect::Fx;
use super::effect::{Audience, Effect, Fact, Layers};
use super::{App, Msg, Part, Parts, measure::Measure};
use crate::config::settings::Settings;
use crate::frame::derive::{self, Geometry};
use crate::layout::msg::Split;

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
    fn layers(&self) -> Layers;
    /// Держит билет к `part` без последнего ответа.
    fn waits_on(&self, part: Part) -> bool;
    /// Обработчик запаниковал: долговечное остаётся, переходное (билеты, протяжки, вопросы,
    /// сроки) сбрасывается. Эффектов нет.
    fn reset_after_panic(&mut self);
    /// Факты своего состояния для повтора после сброса; не владелец таких фактов - ничего.
    /// Прочие эффекты повтора исполнитель исполняет только после сброса самого компонента.
    fn replay(&self, fx: &mut Fx<Self>);
}

/// Компонент `C` в списке `Parts`: только чтение - кадр и обвязка сценариев (методы `view.rs`).
pub(crate) trait Has<C> {
    fn part(&self) -> &C;
}

/// Компонент из списка `components!`: его сообщения и ответы в общих перечислениях.
pub(crate) trait Listed: Component {
    fn msg(msg: Self::Msg) -> Msg;
    fn answer(answer: Self::Answer) -> super::Answer;
}

/// Окно: размер в пикселях, масштаб, развёрнуто ли.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Screen {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) factor: f64,
    pub(crate) maximized: bool,
}

impl From<&Window> for Screen {
    fn from(window: &Window) -> Self {
        let size = window.inner_size();
        Screen {
            width: size.width,
            height: size.height,
            factor: window.scale_factor(),
            maximized: window.is_maximized(),
        }
    }
}

/// Часы исполнителя (`Cx.now`): в прогоне обвязки - её часы, иначе настоящие. Старый путь,
/// который ставит время мимо доставки, берёт его отсюда же.
pub(crate) fn clock() -> Instant {
    #[cfg(test)]
    if let Some(now) = super::harness::now() {
        return now;
    }

    Instant::now()
}

/// Окно кадра; `None` - окна ещё нет (в тестах - окно обвязки или теста).
pub(crate) fn screen(surface: &Option<Surface<OwnedDisplayHandle, Window>>) -> Option<Screen> {
    let screen = surface.as_ref().map(|surface| surface.window().into());
    #[cfg(test)]
    let screen = screen.or_else(super::harness::screen);

    screen
}

/// Окружение одной доставки: снимок один на сообщение, срок или рассылку факта.
pub(crate) struct Cx<'a> {
    pub(crate) now: Instant,
    pub(crate) screen: Screen,
    pub(crate) settings: Arc<Settings>,
    /// Корень открытого проекта (владелец - `Files`).
    pub(crate) root: Option<Arc<Path>>,
    #[expect(
        dead_code,
        reason = "раскладку читают Keymap, Mouse, Panes (Т17в, Т20а, Т21а)"
    )]
    pub(crate) split: Split,
    pub(crate) geometry: Geometry,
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
    Legacy(&'static str, Box<dyn FnOnce(&mut App)>),
    /// Сброс упавшего: рассылка `Fact::Reset`, повтор, затем следствия рассылки (3.10).
    Reset(Part),
    /// Повтор фактов состояния после `Reset` упавшего; `None` - паника вне компонентов.
    Replay(Option<Part>),
}

/// Место шага в трассе сценария (plan.md 3.12): ведёт только обвязка, в работе пусто.
#[cfg(not(test))]
#[derive(Clone, Copy, Default)]
pub(crate) struct Mark;
#[cfg(test)]
pub(crate) use super::harness::Mark;

/// Шаги одного места трассы.
fn marked(steps: Vec<Step>, mark: Mark) -> Vec<(Step, Mark)> {
    steps.into_iter().map(|step| (step, mark)).collect()
}

/// Компонент в списке `Parts`: граница паник его доставок и номер последнего его билета.
pub(crate) struct Slot<C> {
    component: C,
    tickets: u64,
    /// Впрыск паники обвязки: доставка, на которой компонент упадёт, и взведён ли он.
    #[cfg(test)]
    pub(super) trap: Option<super::harness::Step>,
    #[cfg(test)]
    pub(super) sprung: bool,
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

/// Упавший в обработчике (`None` - паника вне компонентов); `reset` - сброс прошёл без паники.
pub(crate) struct Fallen {
    part: Option<Part>,
    reset: bool,
}

impl Fallen {
    pub(super) const OUTSIDE: Fallen = Fallen {
        part: None,
        reset: true,
    };
}

impl<C: Listed> Slot<C> {
    pub(crate) fn new(component: C) -> Self {
        Slot {
            component,
            tickets: 0,
            #[cfg(test)]
            trap: None,
            #[cfg(test)]
            sprung: false,
        }
    }

    /// Работа `work` под границей паник: итог и шаги либо, после паники, сброшенный компонент.
    pub(crate) fn attempt<R>(
        &mut self,
        work: impl FnOnce(&mut C, &mut Fx<C>) -> R,
    ) -> Result<(R, Vec<Step>), Fallen> {
        let mut fx = Fx::new(self.tickets);
        #[cfg(test)]
        let sprung = std::mem::take(&mut self.sprung);
        let done = crate::infra::guard::catch(|| {
            #[cfg(test)]
            assert!(!sprung, "впрыск паники обвязки в {:?}", C::PART);
            work(&mut self.component, &mut fx)
        });
        self.tickets = fx.tickets;
        match done {
            Some(done) => Ok((done, fx.steps)),
            None => Err(Fallen {
                part: Some(C::PART),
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
    fn layers(&self) -> Layers;
    /// Факты повтора; `None` - `replay` запаниковал.
    fn replay(&mut self) -> Option<Vec<Step>>;
    /// Впрыск паники обвязки: следующая доставка `at` упадёт.
    #[cfg(test)]
    fn arm(&mut self, at: super::harness::Step);
}

impl<C: Listed> AnyPart for Slot<C> {
    fn part(&self) -> Part {
        C::PART
    }

    fn on_fact(&mut self, fact: &Fact, cx: &mut Cx) -> Result<Vec<Step>, Fallen> {
        #[cfg(test)]
        self.arrive(super::harness::Kind::Fact, || format!("{fact:?}"));
        self.attempt(|component, fx| component.on_fact(fact, cx, fx))
            .map(|((), steps)| steps)
    }

    fn next_deadline(&self) -> Option<(Instant, &'static str)> {
        self.component.next_deadline()
    }

    fn layers(&self) -> Layers {
        self.component.layers()
    }

    fn on_deadline(&mut self, cx: &mut Cx) -> Result<Vec<Step>, Fallen> {
        #[cfg(test)]
        if let Some((_, name)) = self.component.next_deadline() {
            self.arrive(super::harness::Kind::Deadline, || name.into());
        }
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

    #[cfg(test)]
    fn arm(&mut self, at: super::harness::Step) {
        self.trap = Some(at);
    }
}

/// Снимок окружения доставки: время, окно, настройки, раскладка и её производное.
type Around = (
    Instant,
    Screen,
    Arc<Settings>,
    Option<Arc<Path>>,
    Split,
    Geometry,
);

/// Окружение доставки: снимок и мерка прошлого кадра.
fn cx((now, screen, settings, root, split, geometry): Around, painter: &mut Painter) -> Cx<'_> {
    let measure = Measure(painter, (geometry.pane.0, geometry.scale as f32));
    Cx {
        now,
        screen,
        settings,
        root,
        split,
        geometry,
        measure,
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
    /// Нажатие клавиши: факт `Acted`, затем `KeymapMsg::Key` со слоями всех компонентов (C26).
    pub(crate) fn key(&mut self, pressed: &crate::keymap::pressed::Pressed) {
        let press = crate::keymap::msg::Press {
            stroke: pressed.stroke(),
            modifier: pressed.is_modifier(),
            text: pressed.text.as_ref().map(ToString::to_string),
            repeat: pressed.repeat,
            act: None,
        };
        let layers = self.layers();
        let key = crate::keymap::msg::KeymapMsg::Key { press, layers };
        self.input(Some(super::InputKind::Key), key.into());
    }

    /// Активные слои всех компонентов.
    pub(crate) fn layers(&mut self) -> Layers {
        (self.parts.all().into_iter()).fold(Layers::default(), |all, part| all.join(part.layers()))
    }

    /// Ввод пользователя: факт `Acted` о вводе `acted` (`None` - без факта), затем сообщение
    /// `msg` от цикла.
    pub(crate) fn input(&mut self, acted: Option<super::InputKind>, msg: Msg) {
        #[cfg(not(test))]
        let mark = || Mark;
        #[cfg(test)]
        let mark = || super::harness::opened(None);
        let acted = acted.map(|input| Fact::Acted { input });
        let fact = acted.map(|fact| (Step::Effect(Effect::Fact(fact, Audience::All)), mark()));
        let to = (Step::Effect(Effect::To(msg)), mark());
        self.run(fact.into_iter().chain([to]).collect());
    }

    /// Закрыть окно (`CloseRequested`, кнопка заголовка): решает `Guard`.
    pub(crate) fn close_window(&mut self) {
        let close = crate::guard::msg::GuardMsg::Close;
        self.run_looped(Step::Effect(Effect::To(close.into())));
    }

    /// Окно получило (`true`) или потеряло фокус: факт `Focused` и всё, что он вызвал.
    pub(crate) fn focused(&mut self, focused: bool) {
        self.run_looped(Step::Effect(Effect::Fact(
            Fact::Focused(focused),
            Audience::All,
        )));
    }

    /// Сменились зажатые модификаторы: факт `Modifiers` и всё, что он вызвал.
    pub(crate) fn modifiers(&mut self, mods: pepe_ui::keys::Mods) {
        self.run_looped(Step::Effect(Effect::Fact(
            Fact::Modifiers(mods),
            Audience::All,
        )));
    }

    /// Шаг `step` от цикла событий и всё, что он вызвал.
    fn run_looped(&mut self, step: Step) {
        #[cfg(not(test))]
        let mark = Mark;
        #[cfg(test)]
        let mark = super::harness::opened(None);
        self.run(vec![(step, mark)]);
    }

    /// Сообщение адресату и всё, что оно вызвало, по цепочке.
    pub(crate) fn send(&mut self, msg: impl Into<Msg>) {
        #[cfg(not(test))]
        let mark = Mark;
        #[cfg(test)]
        let mark = super::harness::opened(None);
        self.run(vec![(Step::Effect(Effect::To(msg.into())), mark)]);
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
        self.command_cx(pick, |component, _, fx| work(component, fx))
    }

    /// То же с окружением доставки `Cx`.
    pub(crate) fn command_cx<C: Listed, R>(
        &mut self,
        pick: fn(&mut Parts) -> &mut Slot<C>,
        work: impl FnOnce(&mut C, &mut Cx, &mut Fx<C>) -> R,
    ) -> Option<R> {
        #[cfg(not(test))]
        let mark = Mark;
        #[cfg(test)]
        let mark = super::harness::opened(Some(C::PART));
        let mut cx = cx(self.around(), &mut self.painter);
        let done = pick(&mut self.parts).attempt(|component, fx| work(component, &mut cx, fx));
        let (result, steps) = match done {
            Ok((result, steps)) => (Some(result), marked(steps, mark)),
            Err(fallen) => (None, self.fell(vec![fallen], mark)),
        };
        self.run(steps);

        result
    }

    /// Такт перед кадром: `Fact::Frame` всем от исполнителя; перерисовка из его следствий
    /// отброшена - кадр и так рисуется.
    pub(crate) fn frame_fact(&mut self) {
        #[cfg(not(test))]
        let mark = Mark;
        #[cfg(test)]
        let mark = super::harness::executor();
        let frame = Step::Effect(Effect::Fact(Fact::Frame, Audience::All));
        self.stack(vec![(frame, mark)], true);
    }

    /// Исполняет шаги стеком в глубину: шаги обработчика - в порядке записи, следствия шага -
    /// до следующего. Сверх предела `Fuse::spend` стек события обрывается (паника вне компонентов).
    pub(crate) fn run(&mut self, steps: Vec<(Step, Mark)>) {
        self.stack(steps, false);
    }

    /// То же; `frame` - стек такта `Frame`: `Redraw` отброшен.
    fn stack(&mut self, steps: Vec<(Step, Mark)>, frame: bool) {
        let mut stack: Vec<(Step, Mark)> = steps.into_iter().rev().collect();
        while let Some((step, mark)) = stack.pop() {
            if !self.fuse.spend() {
                log!("цикл эффектов за событие: стек события оборван");
                stack.clear();
                stack.extend(self.fell(vec![Fallen::OUTSIDE], mark).into_iter().rev());
                continue;
            }
            #[cfg(test)]
            let Some(step) = super::harness::pass(step, mark) else {
                continue;
            };
            let next = match step {
                Step::Effect(Effect::To(msg)) => {
                    #[cfg(test)]
                    let mark = super::harness::to(mark, &msg);
                    let mut cx = cx(self.around(), &mut self.painter);
                    match self.parts.deliver(msg, &mut cx) {
                        Ok(steps) => marked(steps, mark),
                        Err(fallen) => self.fell(vec![fallen], mark),
                    }
                }
                Step::Effect(Effect::Fact(fact, audience)) => {
                    self.broadcast(fact, audience, None, mark)
                }
                // Следствия `Reset` видят копии, уже сведённые повтором (3.10, 4).
                Step::Reset(part) => {
                    let replay = (Step::Replay(Some(part)), mark);
                    self.broadcast(Fact::Reset(part), Audience::All, Some(replay), mark)
                }
                Step::Effect(Effect::Redraw) if frame => Vec::new(),
                Step::Effect(effect) => match crate::infra::guard::catch(|| self.execute(effect)) {
                    Some(()) => Vec::new(),
                    None => self.fell(vec![Fallen::OUTSIDE], mark),
                },
                Step::Legacy(_name, bridge) => {
                    #[cfg(test)]
                    let _open = super::harness::enter(mark, _name);
                    match crate::infra::guard::catch(|| bridge(self)) {
                        Some(()) => Vec::new(),
                        None => {
                            #[cfg(test)]
                            let mark = super::harness::opened(None);
                            self.fell(vec![Fallen::OUTSIDE], mark)
                        }
                    }
                }
                Step::Replay(part) => self.replay(part, mark),
            };
            stack.extend(next.into_iter().rev());
        }
    }

    /// Снимок окружения доставки: время, окно, настройки, раскладка, производное до доставки.
    fn around(&self) -> Around {
        let screen = screen(&self.surface).unwrap_or_default();
        let now = clock();
        let settings = Arc::clone(self.parts.config.settings());
        let geometry = derive::geometry(&self.parts, screen);
        let files = &self.parts.files;
        let root = (files.has_project()).then(|| Arc::from(files.tree().root()));

        (
            now,
            screen,
            settings,
            root,
            self.parts.layout.split(),
            geometry,
        )
    }

    /// Атомарная рассылка: все получатели видят факт с одним снимком (у каждого своя копия `Cx`),
    /// их шаги копятся отдельно; упавшие сбрасываются, затем шаг `then`, затем следствия.
    fn broadcast(
        &mut self,
        fact: Fact,
        audience: Audience,
        then: Option<(Step, Mark)>,
        mark: Mark,
    ) -> Vec<(Step, Mark)> {
        #[cfg(test)]
        let mark = super::harness::fact(mark, &fact);
        let around = self.around();
        let (mut steps, mut fallen) = (Vec::new(), Vec::new());
        let parts = self.parts.all();
        #[cfg(test)]
        let parts = super::harness::ordered(parts);
        for part in parts {
            if matches!(audience, Audience::Only(only) if only != part.part()) {
                continue;
            }
            #[cfg(test)]
            let mark = super::harness::member(mark, part.part());
            let mut cx = cx(around.clone(), &mut self.painter);
            match part.on_fact(&fact, &mut cx) {
                Ok(own) => steps.extend(marked(own, mark)),
                Err(down) => fallen.push(down),
            }
            if let Fact::Reset(reset) = fact
                && part.waits_on(reset)
            {
                log!("{:?} ждёт ответа от сброшенного {reset:?}", part.part());
                #[cfg(test)]
                super::harness::broken(format!("{:?}: билет к {reset:?} не забыт", part.part()));
            }
        }
        let mut out = self.fell(fallen, mark);
        out.extend(then);
        out.extend(steps);

        out
    }

    /// Упавшие уже сброшены: `Reset` (повтор - после его рассылки) в порядке `Part`, до остатка
    /// стека; паника вне компонентов - повтор всем (3.10). Сброс с паникой - выход со спасением.
    pub(super) fn fell(&mut self, mut fallen: Vec<Fallen>, mark: Mark) -> Vec<(Step, Mark)> {
        fallen.sort_by_key(|down| down.part);
        let mut steps = Vec::new();
        for down in fallen {
            log!(
                "сброшен запаниковавший {:?} (None - вне компонентов)",
                down.part
            );
            #[cfg(test)]
            let mark =
                super::harness::panic(mark, down.part.map_or_else(Default::default, Into::into));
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
            self.failed();
            steps.push((down.part.map_or(Step::Replay(None), Step::Reset), mark));
        }

        steps
    }

    /// Сообщение о сбое в строке статуса (3.10, п. 5): исполнитель отдаёт его `Notice` сам,
    /// записи в трассе нет.
    fn failed(&mut self) {
        let failure =
            crate::chrome::notice::msg::NoticeMsg::Fail(crate::infra::guard::NOTICE.into());
        let mut cx = cx(self.around(), &mut self.painter);
        if self.parts.deliver(failure.into(), &mut cx).is_err() {
            log!("строка статуса упала на сообщении о сбое");
        }
        self.redraw();
    }

    /// Повтор после сброса `fallen`: упал владелец - его повтор всем (и работа - `Config`), упал
    /// держатель - факты всех владельцев только ему; `None` - факты всех владельцев всем.
    fn replay(&mut self, fallen: Option<Part>, mark: Mark) -> Vec<(Step, Mark)> {
        #[cfg(test)]
        if let Some(fallen) = fallen {
            super::harness::reset_done(&self.parts, fallen);
        }
        let mut steps = Vec::new();
        let mut gave_up = false;
        for part in self.parts.all() {
            let owner = part.part();
            let Some(own) = part.replay() else {
                gave_up = true;
                break;
            };
            let (audience, itself) = match fallen {
                Some(fallen) if fallen != owner => (Audience::Only(fallen), false),
                Some(_) => (Audience::All, true),
                None => (Audience::All, false),
            };
            #[cfg(test)]
            let mark = super::harness::member(mark, owner);
            steps.extend(own.into_iter().filter_map(|step| match step {
                Step::Effect(Effect::Fact(fact, _)) => {
                    Some((Step::Effect(Effect::Fact(fact, audience)), mark))
                }
                step => itself.then_some((step, mark)),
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

    /// Планировщик сроков: наступившие сроки срабатывают по (время, порядок `Part`), каждый под
    /// своей границей паник, со своими следствиями; возвращает ближайший оставшийся.
    pub(crate) fn deadlines(&mut self, now: Instant) -> Option<Instant> {
        let mut due: Vec<(Instant, Part, &'static str)> = (self.parts.all().into_iter())
            .filter_map(|part| Some((part.next_deadline()?, part.part())))
            .filter(|&((at, _), _)| at <= now)
            .map(|((at, name), part)| (at, part, name))
            .collect();
        due.sort();
        for (_, part, _name) in due {
            // Следствия прежнего срока могли снять этот.
            let due = self.parts.get(part).next_deadline();
            if due.is_none_or(|(at, _)| at > now) {
                continue;
            }
            #[cfg(not(test))]
            let mark = Mark;
            #[cfg(test)]
            let mark = super::harness::deadline(part, _name);
            let mut cx = cx(self.around(), &mut self.painter);
            cx.now = now;
            let steps = match self.parts.get(part).on_deadline(&mut cx) {
                Ok(steps) => marked(steps, mark),
                Err(fallen) => self.fell(vec![fallen], mark),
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
        let dirty = (self.parts.texts).dirty_snapshots(|editor| editor.buffer().is_supported());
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
    use crate::app::harness::probe::ProbeMsg;
    use crate::app::tests::{text, with_tab};
    use crate::app::{Event, Fx};
    use crate::chrome::{busy::Busy, busy::msg::BackgroundWork, busy::msg::BusyMsg};
    use crate::editor::pointer::Mouse;

    /// Начало записи от имени `Disk`.
    fn saving() -> BusyMsg {
        BusyMsg::Begin {
            work: BackgroundWork::Saving,
            by: ask::by(Part::Disk),
        }
    }

    fn begin(app: &mut App, work: BackgroundWork) {
        let by = ask::by(Part::Disk);
        app.send(BusyMsg::Begin { work, by });
    }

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
        begin(&mut app, BackgroundWork::Saving);
        fall_in_mouse(&mut app);
        // Запаниковавший компонент сброшен: картинку никто не тянет.
        assert!(!app.parts.mouse.panning());
        // Остальные не тронуты.
        assert!(app.parts.busy.has(BackgroundWork::Saving));
        assert_eq!(text(&app), "fn main() {}");
        assert_eq!(
            crate::app::tests::notice(&app),
            Some(crate::infra::guard::NOTICE)
        );
        assert!(!app.fuse.tripped());
        // Работа идёт дальше: следующее сообщение обрабатывается.
        begin(&mut app, BackgroundWork::Opening);
        assert!(app.parts.busy.has(BackgroundWork::Opening));
    }

    #[test]
    fn panicking_router_command_resets_only_its_component() {
        let (mut app, _events) = with_tab("a.rs", "fn main() {}");
        begin(&mut app, BackgroundWork::Saving);
        let shown = app.parts.panes.len();
        let done: Option<()> = command!(app.mouse, |mouse, fx| {
            mouse.start_panning();
            fx.redraw();
            assert!(shown == usize::MAX, "сбой в команде");
        });
        assert_eq!(done, None);
        assert!(!app.parts.mouse.panning());
        assert!(app.parts.busy.has(BackgroundWork::Saving));
        assert_eq!(text(&app), "fn main() {}");
        // Команда без паники отдаёт свой итог.
        assert_eq!(command!(app.mouse, |mouse, _| mouse.panning()), Some(false));
    }

    #[test]
    fn third_component_panic_in_a_row_sets_the_exit_error() {
        let (mut app, _events) = with_tab("a.rs", "");
        for _ in 0..3 {
            fall_in_mouse(&mut app);
        }
        assert!(app.fuse.tripped());
    }

    fn redraws(count: usize) -> Vec<(Step, Mark)> {
        marked(
            (0..count).map(|_| Step::Effect(Effect::Redraw)).collect(),
            Mark::default(),
        )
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
        // Бесконечная цепочка обрывается как паника события; третья за 10 с - выход.
        for _ in 0..2 {
            assert!(app.boundary(|app| app.send(ProbeMsg::Again)));
        }
        assert!(!app.fuse.tripped());
        app.boundary(|app| app.send(ProbeMsg::Again));
        assert!(app.fuse.tripped());
    }

    #[test]
    fn due_deadline_fires_once_and_the_next_one_is_returned() {
        let (mut app, _events) = with_tab("a.rs", "");
        let now = Instant::now();
        app.parts.mouse.tip_due_by(Some(now));
        begin(&mut app, BackgroundWork::Saving);
        let next = app.deadlines(now);
        assert!(next.is_some_and(|at| at > now));
        assert_eq!(app.deadlines(now), next);
    }

    #[test]
    fn effects_keep_their_order_and_tickets_are_new() {
        let (mut app, _events) = with_tab("a.rs", "");
        let mut fx = Fx::<Busy>::new(0);
        fx.to(BusyMsg::Begin {
            work: BackgroundWork::Saving,
            by: fx.by(),
        });
        fx.redraw();
        fx.fact(Fact::Reset(Part::Mouse));
        let (first, _) = fx.ask::<Mouse>();
        let (second, _) = fx.ask::<Mouse>();
        assert_ne!(first, second);
        fx.legacy("выход", |app| app.fuse.leave());
        assert_eq!(fx.by(), ask::by(Part::Busy));
        let kinds: Vec<&str> = (fx.steps.iter())
            .map(|step| match step {
                Step::Effect(Effect::To(Msg::Busy(BusyMsg::Begin { .. }))) => "to",
                Step::Effect(Effect::Redraw) => "redraw",
                Step::Effect(Effect::Fact(Fact::Reset(Part::Mouse), Audience::All)) => "reset",
                Step::Legacy(..) => "legacy",
                _ => "другое",
            })
            .collect();
        assert_eq!(kinds, ["to", "redraw", "reset", "legacy"]);
        app.run(marked(fx.steps, Mark::default()));
        assert!(app.fuse.leaving());
    }

    #[test]
    fn fallen_thread_answers_its_owner_once_with_lost() {
        let (mut app, events) = with_tab("a.rs", "");
        app.within(
            |parts| &mut parts.busy,
            |_, fx| {
                let lost = saving();
                fx.background("проба отказа", || panic!("поток упал"), lost);
            },
        );
        let reply = events.recv_timeout(Duration::from_secs(10));
        let lost = saving();
        assert!(matches!(reply, Ok(Event::Reply(Msg::Busy(work))) if work == lost));
        assert!(events.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn answered_thread_sends_no_lost_and_is_joined_on_exit() {
        let (mut app, events) = with_tab("a.rs", "");
        app.within(
            |parts| &mut parts.busy,
            |_, fx| {
                let job = |reply: Reply<Busy>| reply.last(saving());
                let lost = BusyMsg::End {
                    work: BackgroundWork::Opening,
                    by: ask::by(Part::Busy),
                };
                fx.stream("проба ответа", job, lost, Keep::JoinOnExit);
            },
        );
        app.fuse.join_threads();
        let replies: Vec<Event> = events.try_iter().collect();
        let answer = saving();
        assert!(matches!(&replies[..], [Event::Reply(Msg::Busy(work))] if *work == answer));
    }

    #[test]
    fn layers_are_a_set() {
        use crate::app::Layer;
        let layers = Layers::default().with(Layer::Modal).with(Layer::Editor);
        assert!(layers.has(Layer::Modal) && layers.has(Layer::Editor));
        assert!(!layers.has(Layer::Menu));
    }

    #[test]
    fn pending_forgets_tickets_to_the_reset_part() {
        let mut pending = Pending::default();
        let (to_mouse, _) = ask::ask::<Mouse>(Part::Busy, 1);
        let (to_busy, _) = ask::ask::<Busy>(Part::Mouse, 2);
        // Номер свой у каждого спрашивающего: билет другого с тем же номером - другой.
        let (other, _) = ask::ask::<Mouse>(Part::Texts, 1);
        assert_ne!(other, to_mouse);
        pending.wait(to_mouse, "мышь");
        pending.wait(to_busy, "работа");
        assert!(pending.waits_on(Part::Mouse) && pending.get(to_mouse) == Some(&"мышь"));
        pending.forget(Part::Mouse);
        assert!(!pending.waits_on(Part::Mouse) && pending.waits_on(Part::Busy));
        assert_eq!(pending.take(to_busy), Some("работа"));
        assert_eq!(pending.take(to_busy), None);
    }
}
