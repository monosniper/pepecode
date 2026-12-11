//! Граница паник: запись паники в журнал, перехват паники обработчика события и фонового
//! потока, предохранитель от череды паник. `catch_unwind` и запуск потоков - только здесь.

use std::{
    backtrace::Backtrace,
    panic::{self, AssertUnwindSafe},
    sync::OnceLock,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::infra::proxy::Proxy;
use crate::text::{Text, t};

/// Сообщение в строке статуса о перехваченной панике; щелчок по нему открывает журнал.
pub const NOTICE: &str = t(Text::InternalError);
/// Имя потока журнала: его паника не ждёт записи журнала.
pub const LOG_THREAD: &str = "журнал";
/// Предохранитель: столько паник за `SPAN` - выход.
const PANIC_LIMIT: usize = 3;
const SPAN: Duration = Duration::from_secs(10);
/// Предел эффектов на одно событие цикла: больше - цикл сообщений, обработка как паника события.
const EFFECT_LIMIT: usize = 10_000;

/// Куда фоновый поток сообщает о своей панике: имя потока.
static REPORT: OnceLock<Proxy<String>> = OnceLock::new();

/// Ставит обработчик паники: сообщение, место, стек, версия и поток - в журнал.
pub fn install() {
    let default = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        let thread = thread::current();
        log!(
            "паника в потоке {}, pepe {}: {panic}\n{}",
            thread.name().unwrap_or("без имени"),
            env!("CARGO_PKG_VERSION"),
            Backtrace::force_capture()
        );
        if thread.name() != Some(LOG_THREAD) {
            crate::infra::log::flush();
        }
        default(panic);
    }));
}

/// Паника фонового потока приходит в `proxy` именем потока.
pub fn report_to(proxy: Proxy<String>) {
    let _ = REPORT.set(proxy);
}

/// Делает `work`; `None` - она запаниковала.
pub fn catch<R>(work: impl FnOnce() -> R) -> Option<R> {
    panic::catch_unwind(AssertUnwindSafe(work)).ok()
}

/// Разборщик чужих данных `work`: паника на кривом файле - ошибка `failure`, а поток,
/// открывающий файл, доходит до конца.
pub fn guarded<T>(failure: &str, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch(work).unwrap_or_else(|| Err(failure.to_owned()))
}

/// Запускает поток приложения `name`. Паника потока уходит в журнал и в интерфейс, затем
/// поток завершается ею же: `join` получает `Err`, как без помощника.
pub fn spawn<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> JoinHandle<T> {
    let builder = thread::Builder::new().name(name.to_owned());
    #[cfg(test)]
    if dry::skips(name) {
        // `join` такого потока - `Err`, как у упавшего.
        let skipped = builder.spawn(|| panic::resume_unwind(Box::new(())));
        return skipped.expect("поток не запущен");
    }
    let name = name.to_owned();
    let thread = builder.spawn(move || match panic::catch_unwind(AssertUnwindSafe(work)) {
        Ok(done) => done,
        Err(panic) => {
            report_thread_panic(&name);
            panic::resume_unwind(panic)
        }
    });

    thread.expect("поток не запущен")
}

/// Тесты без фоновой работы: потоки, запущенные из этого потока теста, не работают, их имена
/// копятся по порядку запуска.
#[cfg(test)]
pub mod dry {
    use std::cell::RefCell;

    thread_local! {
        static NAMES: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    }

    /// Потоки этого потока теста дальше не запускаются.
    pub fn start() {
        NAMES.with_borrow_mut(|names| *names = Some(Vec::new()));
    }

    /// Имена потоков, не запущенных с прошлого вызова.
    pub fn taken() -> Vec<String> {
        NAMES.with_borrow_mut(|names| names.as_mut().map(std::mem::take).unwrap_or_default())
    }

    /// Поток теста исполняет задание обвязки сам: потоки задания (чтение вывода процесса и
    /// подобные) работают до `resume`, как в работе.
    pub fn pause() -> Option<Vec<String>> {
        NAMES.with_borrow_mut(Option::take)
    }

    /// Снова без фоновой работы, с именами, накопленными до `pause`.
    pub fn resume(names: Option<Vec<String>>) {
        NAMES.with_borrow_mut(|kept| *kept = names);
    }

    pub(super) fn skips(name: &str) -> bool {
        NAMES
            .with_borrow_mut(|names| names.as_mut().map(|names| names.push(name.to_owned())))
            .is_some()
    }
}

/// Поток `name`, который после паники начинает `work` заново: рабочий поток очереди не
/// умирает навсегда. Обычный возврат `work` завершает поток.
pub fn spawn_lasting(name: &str, mut work: impl FnMut() + Send + 'static) -> JoinHandle<()> {
    let own = name.to_owned();
    spawn(name, move || {
        while catch(&mut work).is_none() {
            report_thread_panic(&own);
            log!("поток {own} начат заново");
        }
    })
}

fn report_thread_panic(name: &str) {
    if let Some(report) = REPORT.get() {
        // Ошибка отправки означает, что цикл событий уже завершён.
        let _ = report.send_event(name.to_owned());
    }
}

/// Предохранитель границы событий: череда паник подряд - выход, а не бесконечные сбои.
#[derive(Default)]
pub struct PanicCounter(Vec<Instant>);

impl PanicCounter {
    /// Отмечает панику в `now`; `true` - третья за 10 с.
    pub fn register_panic(&mut self, now: Instant) -> bool {
        self.0.retain(|&at| now.duration_since(at) < SPAN);
        self.0.push(now);

        self.0.len() >= PANIC_LIMIT
    }
}

/// Предохранитель цикла событий, ошибка, с которой цикл завершается, и выход без ошибки:
/// цикл читает их после каждого события; счёт эффектов события; потоки, которые ждёт выход.
#[derive(Default)]
pub(crate) struct Fuse {
    panics: PanicCounter,
    error: Option<Box<dyn std::error::Error>>,
    leaving: bool,
    effects: usize,
    threads: Vec<JoinHandle<()>>,
}

impl Fuse {
    /// Началось событие цикла: его эффекты считаются с нуля.
    pub(crate) fn event_began(&mut self) {
        self.effects = 0;
    }

    /// Исполняется ещё один эффект события; `false` - предел превышен, счёт снова с нуля
    /// (эффекты обработки этой паники считаются отдельно).
    pub(crate) fn spend(&mut self) -> bool {
        self.effects += 1;
        if self.effects <= EFFECT_LIMIT {
            return true;
        }
        log!("больше {EFFECT_LIMIT} эффектов за событие: цикл сообщений");
        self.effects = 0;

        false
    }

    /// Паника в `now`; `true` - череда: ошибка выхода поставлена.
    pub(crate) fn panicked(&mut self, now: Instant) -> bool {
        if !self.panics.register_panic(now) {
            return false;
        }
        log!("три паники за 10 с: выход");
        self.error
            .get_or_insert_with(|| t(Text::PanicSeries).into());

        true
    }

    /// Ошибка выхода; первая остаётся.
    pub(crate) fn fail(&mut self, error: Box<dyn std::error::Error>) {
        self.error.get_or_insert(error);
    }

    /// Окно закрывается после этого события.
    pub(crate) fn leave(&mut self) {
        self.leaving = true;
    }

    pub(crate) fn leaving(&self) -> bool {
        self.leaving
    }

    /// Выход дождётся этого потока.
    pub(crate) fn join_on_exit(&mut self, thread: JoinHandle<()>) {
        self.threads.push(thread);
    }

    pub(crate) fn join_threads(&mut self) {
        for thread in self.threads.drain(..) {
            // Упавший поток уже в журнале.
            let _ = thread.join();
        }
    }

    /// Пора выходить с ошибкой.
    pub(crate) fn tripped(&self) -> bool {
        self.error.is_some()
    }

    pub(crate) fn error(&self) -> Option<&dyn std::error::Error> {
        self.error.as_deref()
    }

    pub(crate) fn into_outcome(self) -> Result<(), Box<dyn std::error::Error>> {
        self.error.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caught_panic_is_none_and_parser_panic_is_an_error() {
        assert_eq!(catch(|| 1), Some(1));
        assert_eq!(catch(|| panic!("x")), None::<()>);
        let failed: Result<(), String> = guarded("упал", || panic!("x"));
        assert_eq!(failed, Err("упал".into()));
    }

    #[test]
    fn panic_counter_trips_on_the_third_panic_within_ten_seconds() {
        let start = Instant::now();
        let mut counter = PanicCounter::default();
        assert!(!counter.register_panic(start));
        assert!(!counter.register_panic(start + Duration::from_secs(5)));
        // Первая паника вышла из окна в 10 с.
        assert!(!counter.register_panic(start + Duration::from_secs(12)));
        assert!(counter.register_panic(start + Duration::from_secs(13)));
    }

    #[test]
    fn fallen_thread_ends_with_its_panic() {
        let fallen = spawn("тест", || panic!("упал"));
        assert!(fallen.join().is_err());
        assert_eq!(spawn("тест", || 7).join().unwrap(), 7);
    }

    #[test]
    fn lasting_thread_starts_again_after_a_panic() {
        let (asks, queue) = std::sync::mpsc::channel::<u32>();
        let (done, results) = std::sync::mpsc::channel();
        let worker = spawn_lasting("тест", move || {
            // Просьбы кончились и очередь закрыта: поток завершается.
            for ask in queue.iter() {
                assert_ne!(ask, 1, "просьба 1 роняет поток");
                done.send(ask).unwrap();
            }
        });
        for ask in [2, 1, 3] {
            asks.send(ask).unwrap();
        }
        drop(asks);
        let wait = Duration::from_secs(10);
        assert_eq!(results.recv_timeout(wait), Ok(2));
        assert_eq!(results.recv_timeout(wait), Ok(3));
        worker.join().unwrap();
    }
}
