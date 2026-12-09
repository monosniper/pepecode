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
const FUSE_COUNT: usize = 3;
const SPAN: Duration = Duration::from_secs(10);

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
    let name = name.to_owned();
    let thread = builder.spawn(move || match panic::catch_unwind(AssertUnwindSafe(work)) {
        Ok(done) => done,
        Err(panic) => {
            fallen(&name);
            panic::resume_unwind(panic)
        }
    });

    thread.expect("поток не запущен")
}

/// Поток `name`, который после паники начинает `work` заново: рабочий поток очереди не
/// умирает навсегда. Обычный возврат `work` завершает поток.
pub fn spawn_lasting(name: &str, mut work: impl FnMut() + Send + 'static) -> JoinHandle<()> {
    let own = name.to_owned();
    spawn(name, move || {
        while catch(&mut work).is_none() {
            fallen(&own);
            log!("поток {own} начат заново");
        }
    })
}

fn fallen(name: &str) {
    if let Some(report) = REPORT.get() {
        // Ошибка отправки означает, что цикл событий уже завершён.
        let _ = report.send_event(name.to_owned());
    }
}

/// Предохранитель границы событий: череда паник подряд - выход, а не бесконечные сбои.
#[derive(Default)]
pub struct Fuse(Vec<Instant>);

impl Fuse {
    /// Отмечает панику в `now`; `true` - третья за 10 с.
    pub fn trip(&mut self, now: Instant) -> bool {
        self.0.retain(|&at| now.duration_since(at) < SPAN);
        self.0.push(now);

        self.0.len() >= FUSE_COUNT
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
    fn fuse_trips_on_the_third_panic_within_ten_seconds() {
        let start = Instant::now();
        let mut fuse = Fuse::default();
        assert!(!fuse.trip(start));
        assert!(!fuse.trip(start + Duration::from_secs(5)));
        // Первая паника вышла из окна в 10 с.
        assert!(!fuse.trip(start + Duration::from_secs(12)));
        assert!(fuse.trip(start + Duration::from_secs(13)));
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
