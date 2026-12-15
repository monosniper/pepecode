//! Граница паник: запись паники в журнал, перехват паники обработчика события и фонового
//! потока. `catch_unwind` и запуск потоков - только здесь.

use std::{
    backtrace::Backtrace,
    panic::{self, AssertUnwindSafe},
    sync::OnceLock,
    thread::{self, JoinHandle},
};

use crate::infra::proxy::Proxy;
use crate::text::{Text, t};

/// Сообщение в строке статуса о перехваченной панике; щелчок по нему открывает журнал.
pub const NOTICE: &str = t(Text::InternalError);
/// Имя потока журнала: его паника не ждёт записи журнала.
pub const LOG_THREAD: &str = "журнал";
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
    #[cfg(feature = "tests")]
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
#[cfg(feature = "tests")]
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

fn report_thread_panic(name: &str) {
    if let Some(report) = REPORT.get() {
        // Ошибка отправки означает, что цикл событий уже завершён.
        let _ = report.send_event(name.to_owned());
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
    fn fallen_thread_ends_with_its_panic() {
        let fallen = spawn("тест", || panic!("упал"));
        assert!(fallen.join().is_err());
        assert_eq!(spawn("тест", || 7).join().unwrap(), 7);
    }
}
