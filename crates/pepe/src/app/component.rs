//! Компоненты приложения: общий трейт, очередь эффектов, планировщик сроков и граница паник
//! одного компонента.

use std::time::Instant;

use super::{App, Effect, Event, Proxy};

/// Подсистема со своим состоянием. Чужого состояния не видит: другим компонентам пишет
/// эффектами, кадр читает её узкие методы.
pub(crate) trait Component {
    /// Имя для журнала.
    fn name(&self) -> &'static str;

    /// Ближайший срок компонента: к нему цикл событий проснётся и позовёт `on_deadline`.
    fn next_deadline(&self) -> Option<Instant>;

    /// Наступил срок `next_deadline` (к `now`): компонент делает своё и снимает его.
    fn on_deadline(&mut self, now: Instant, fx: &mut Effects);

    /// Обработчик компонента запаниковал: состояние - в безопасное (закрыть свои окошки,
    /// забыть незавершённые запросы); остальные компоненты не тронуты.
    fn reset_after_panic(&mut self, fx: &mut Effects);
}

/// Компонент, принимающий сообщения `M`.
pub(crate) trait Handles<M>: Component {
    fn handle(&mut self, message: M, fx: &mut Effects);
}

/// Эффекты, которые обработчик просит исполнить после себя.
#[derive(Default)]
pub(crate) struct Effects(Vec<Effect>);

impl Effects {
    pub(crate) fn push(&mut self, effect: Effect) {
        self.0.push(effect);
    }

    pub(crate) fn redraw(&mut self) {
        self.push(Effect::Redraw);
    }

    /// Итог работы: ошибка - в строку статуса, без неё - новый кадр.
    pub(crate) fn report(&mut self, failure: Option<String>) {
        self.push(failure.map_or(Effect::Redraw, Effect::Fail));
    }

    /// Фоновый поток `name` делает `job`; ему дана очередь событий окна.
    pub(crate) fn spawn(&mut self, name: &'static str, job: impl FnOnce(Proxy) + Send + 'static) {
        self.push(Effect::Spawn(name, Box::new(job)));
    }

    /// Фоновая работа `job`; её итог приходит событием.
    pub(crate) fn background(&mut self, job: impl FnOnce() -> Event + Send + 'static) {
        self.spawn("фоновая работа", move |proxy| {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(job());
        });
    }
}

/// Работа `work` над одним компонентом под границей паник: при панике её эффекты
/// отбрасываются, компонент сбрасывается `reset_after_panic`; `Err` - имя запаниковавшего и
/// эффекты сброса.
pub(super) fn isolated<C: Component + ?Sized>(
    component: &mut C,
    work: impl FnOnce(&mut C, &mut Effects),
) -> Result<Effects, (&'static str, Effects)> {
    attempt(component, work).map(|((), fx)| fx)
}

/// То же, что `isolated`, с итогом работы `R`.
pub(super) fn attempt<C: Component + ?Sized, R>(
    component: &mut C,
    work: impl FnOnce(&mut C, &mut Effects) -> R,
) -> Result<(R, Effects), (&'static str, Effects)> {
    let mut fx = Effects::default();
    if let Some(done) = crate::infra::guard::catch(|| work(component, &mut fx)) {
        return Ok((done, fx));
    }
    let mut reset = Effects::default();
    // Паника внутри сброса не мешает остальному.
    crate::infra::guard::catch(|| component.reset_after_panic(&mut reset));

    Err((component.name(), reset))
}

/// Команда маршрутизатора компоненту `app.field` под его границей паник: замыкание `work`
/// получает компонент и эффекты, чужие поля `App` берёт только чтением; эффекты исполняются
/// следом. Итог - `Some` итога команды, `None` - она запаниковала и компонент сброшен.
macro_rules! command {
    ($app:ident . $field:ident, $work:expr) => {{
        let done = $crate::app::component::attempt(&mut $app.$field, $work);
        $app.conclude(done)
    }};
}
pub(crate) use command;

impl App {
    /// Сообщение `message` компоненту, которого выбирает `pick`, и эффекты, которые оно
    /// вызвало, по цепочке.
    pub(crate) fn send<C, M>(&mut self, pick: fn(&mut App) -> &mut C, message: M)
    where
        C: Handles<M>,
    {
        let fx = self.deliver(pick, message);
        self.run_effects(fx);
    }

    /// Сообщение компоненту под его границей паник; возвращает эффекты обработчика или,
    /// после паники, эффекты сброса.
    pub(super) fn deliver<C, M>(&mut self, pick: fn(&mut App) -> &mut C, message: M) -> Effects
    where
        C: Handles<M>,
    {
        let done = isolated(pick(self), |component, fx| component.handle(message, fx));
        self.settle(done)
    }

    /// Работа `work` над компонентом, которого выбирает `pick`, под его границей паник, и
    /// эффекты, которые она вызвала.
    pub(crate) fn within<C: Component>(
        &mut self,
        pick: fn(&mut App) -> &mut C,
        work: impl FnOnce(&mut C, &mut Effects),
    ) {
        let done = isolated(pick(self), work);
        let fx = self.settle(done);
        self.run_effects(fx);
    }

    /// Планировщик сроков: наступившие сроки всех компонентов срабатывают, каждый под своей
    /// границей паник; возвращает ближайший оставшийся.
    pub(crate) fn deadlines(&mut self, now: Instant) -> Option<Instant> {
        let mut outcomes = Vec::new();
        for component in self.components() {
            if component.next_deadline().is_some_and(|at| at <= now) {
                outcomes.push(isolated(component, |component, fx| {
                    component.on_deadline(now, fx)
                }));
            }
        }
        for done in outcomes {
            let fx = self.settle(done);
            self.run_effects(fx);
        }

        (self.components().into_iter())
            .filter_map(|component| component.next_deadline())
            .min()
    }

    /// Итог команды компонента: эффекты исполняются, итог возвращается; после паники -
    /// эффекты сброса и `None`.
    pub(super) fn conclude<R>(
        &mut self,
        done: Result<(R, Effects), (&'static str, Effects)>,
    ) -> Option<R> {
        let (result, fx) = match done {
            Ok((result, fx)) => (Some(result), fx),
            Err((name, reset)) => {
                self.component_panicked(name);
                (None, reset)
            }
        };
        self.run_effects(fx);

        result
    }

    /// Итог обработчика компонента: его эффекты либо, после паники, эффекты сброса.
    pub(super) fn settle(&mut self, done: Result<Effects, (&'static str, Effects)>) -> Effects {
        match done {
            Ok(fx) => fx,
            Err((name, reset)) => {
                self.component_panicked(name);
                reset
            }
        }
    }

    /// Исполняет эффекты стеком в глубину: эффекты обработчика - в порядке записи, следствия
    /// эффекта - до следующего эффекта. Сверх предела `Fuse::spend` - паника события.
    pub(crate) fn run_effects(&mut self, fx: Effects) {
        let mut stack: Vec<Effect> = fx.0.into_iter().rev().collect();
        while let Some(effect) = stack.pop() {
            assert!(self.fuse.spend(), "цикл эффектов за событие");
            stack.extend(self.execute(effect).0.into_iter().rev());
        }
    }

    /// Текст вкладок с несохранёнными правками - в каталог восстановления проекта: в UI-потоке,
    /// сразу после паники.
    pub(crate) fn rescue(&mut self) {
        let Some(dir) = self.session.rescue_dir() else {
            return;
        };
        let dirty = self
            .tabs
            .dirty_snapshots(|editor| editor.buffer().is_supported());
        for (snapshot, _) in dirty {
            let path = snapshot.path().display();
            match crate::project::rescue_files::write(&dir, snapshot.path(), &snapshot.text()) {
                Ok(()) => log!("правки сохранены для восстановления: {path}"),
                Err(error) => log!("правки {path} не сохранены: {error}"),
            }
        }
    }

    /// Паника в обработчике компонента `name`: он уже сброшен. Правки - в аварийное
    /// сохранение, в строку статуса - сообщение; череда паник - выход.
    fn component_panicked(&mut self, name: &str) {
        log!("компонент {name} запаниковал и сброшен");
        crate::infra::guard::catch(|| self.rescue());
        // Ошибка череды завершает цикл событий на выходе из его точки входа.
        if self.fuse.panicked(Instant::now()) {
            return;
        }
        self.fail(crate::infra::guard::NOTICE.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{text, with_tab};
    use crate::chrome::status::BackgroundWork;

    /// Сообщение, на котором обработчик мыши начинает тянуть картинку и падает.
    struct Boom;

    impl Handles<Boom> for crate::editor::pointer::Mouse {
        fn handle(&mut self, _: Boom, fx: &mut Effects) {
            self.start_panning();
            fx.redraw();
            panic!("сбой в обработчике");
        }
    }

    #[test]
    fn panic_in_one_component_resets_it_and_leaves_the_others() {
        let (mut app, _events) = with_tab("a.rs", "fn main() {}");
        app.begin(BackgroundWork::Saving);
        app.send(|app| &mut app.mouse, Boom);
        // Запаниковавший компонент сброшен: картинку никто не тянет.
        assert!(app.mouse.pan().is_none());
        // Остальные не тронуты.
        assert!(app.busy.has(BackgroundWork::Saving));
        assert_eq!(text(&app), "fn main() {}");
        assert_eq!(app.notice.text(), Some(crate::infra::guard::NOTICE));
        assert!(!app.fuse.tripped());
        // Работа идёт дальше: следующее сообщение обрабатывается.
        app.begin(BackgroundWork::Opening);
        assert!(app.busy.has(BackgroundWork::Opening));
    }

    #[test]
    fn panicking_router_command_resets_only_its_component() {
        let (mut app, _events) = with_tab("a.rs", "fn main() {}");
        app.begin(BackgroundWork::Saving);
        let shown = app.tabs.len();
        let done: Option<()> = command!(app.mouse, |mouse, fx| {
            mouse.start_panning();
            fx.redraw();
            assert!(shown == usize::MAX, "сбой в команде");
        });
        assert_eq!(done, None);
        assert!(app.mouse.pan().is_none());
        assert!(app.busy.has(BackgroundWork::Saving));
        assert_eq!(text(&app), "fn main() {}");
        assert_eq!(app.notice.text(), Some(crate::infra::guard::NOTICE));
        // Команда без паники отдаёт свой итог.
        assert_eq!(command!(app.mouse, |mouse, _| mouse.pan()), Some(None));
    }

    #[test]
    fn third_component_panic_in_a_row_sets_the_exit_error() {
        let (mut app, _events) = with_tab("a.rs", "");
        for _ in 0..3 {
            app.send(|app| &mut app.mouse, Boom);
        }
        assert!(app.fuse.tripped());
    }

    fn redraws(count: usize) -> Effects {
        let mut fx = Effects::default();
        (0..count).for_each(|_| fx.redraw());

        fx
    }

    #[test]
    fn endless_effect_chain_is_cut_as_an_event_panic() {
        let (mut app, _events) = with_tab("a.rs", "");
        // Предел - на событие: два события почти до предела проходят целиком.
        for _ in 0..2 {
            let mut done = false;
            assert!(app.boundary(|app| {
                app.run_effects(redraws(9_000));
                done = true;
            }));
            assert!(done);
        }
        // Бесконечная цепочка обрывается паникой события; третья за 10 с - выход.
        for _ in 0..2 {
            assert!(app.boundary(|app| loop {
                app.run_effects(redraws(1));
            }));
        }
        assert!(!app.fuse.tripped());
        assert!(!app.boundary(|app| loop {
            app.run_effects(redraws(1));
        }));
        assert!(app.fuse.tripped());
    }

    #[test]
    fn due_deadline_fires_once_and_the_next_one_is_returned() {
        let (mut app, _events) = with_tab("a.rs", "");
        let now = Instant::now();
        app.mouse.tip_due_by(Some(now));
        app.begin(BackgroundWork::Saving);
        let next = app.deadlines(now);
        assert!(next.is_some_and(|at| at > now));
        assert_eq!(app.deadlines(now), next);
    }
}
