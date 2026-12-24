//! Перехват паник: записывает панику в журнал и не даёт ей завершить редактор. Только здесь
//! запускаются потоки. Паники компонентов и работ перехватывает исполнитель (`exec` в `pepe`).

use std::{
    backtrace::Backtrace,
    panic::{self, AssertUnwindSafe},
    sync::OnceLock,
    thread::{self, JoinHandle},
};

use crate::infra::proxy::Proxy;
use crate::text::{UiText, t};
use crate::updates::app_version::AppVersion;

/// Сообщение в строке статуса о перехваченной панике; щелчок по нему открывает журнал.
pub fn internal_error() -> &'static str {
    t(UiText::InternalError)
}

/// Имя потока журнала. При панике в нём самом нельзя ждать записи журнала.
pub const LOG_THREAD: &str = "журнал";
/// Куда фоновый поток отправляет своё имя, если запаниковал.
static REPORT: OnceLock<Proxy<String>> = OnceLock::new();

/// Ставит обработчик паники, который пишет в журнал сообщение, место, стек, версию и поток.
pub fn install() {
    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        let thread = thread::current();
        log!(
            "паника в потоке {}, pepe {}: {panic}\n{}",
            thread.name().unwrap_or("без имени"),
            AppVersion::current(),
            Backtrace::force_capture()
        );
        if thread.name() != Some(LOG_THREAD) {
            crate::infra::log::flush();
        }
        default_hook(panic);
    }));
}

/// Выполняет `work`; `None` - она запаниковала.
pub fn catch<R>(work: impl FnOnce() -> R) -> Option<R> {
    panic::catch_unwind(AssertUnwindSafe(work)).ok()
}

/// Выполняет разбор чужих данных `work`. Паника на испорченном файле становится ошибкой `failure`,
/// и поток, который открывает файл, продолжает работу.
pub fn guarded<T>(failure: &str, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch(work).unwrap_or_else(|| Err(failure.to_owned()))
}

/// Запускает поток приложения `name`. О панике в нём узнают журнал и интерфейс, после чего поток
/// завершается с ней же: `join` возвращает `Err`, как у обычного потока.
pub fn spawn<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> JoinHandle<T> {
    let builder = thread::Builder::new().name(name.to_owned());
    #[cfg(feature = "tests")]
    if dry::skips(name) {
        // `join` этого потока вернёт `Err`, как у запаниковавшего.
        let skipped = builder.spawn(|| panic::resume_unwind(Box::new(())));
        return skipped.expect("поток не запущен");
    }
    let name = name.to_owned();
    let thread = builder.spawn(move || match panic::catch_unwind(AssertUnwindSafe(work)) {
        Ok(result) => result,
        Err(panic) => {
            report_thread_panic(&name);
            panic::resume_unwind(panic)
        }
    });

    thread.expect("поток не запущен")
}

/// Режим тестов без фоновой работы: потоки, запущенные из этого потока теста, ничего не делают, а
/// их имена копятся по порядку запуска.
#[cfg(feature = "tests")]
pub mod dry {
    use std::cell::RefCell;

    thread_local! {
        static NAMES: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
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
        let result: Result<(), String> = guarded("упал", || panic!("x"));
        assert_eq!(result, Err("упал".into()));
    }

    #[test]
    fn fallen_thread_ends_with_its_panic() {
        let thread = spawn("тест", || panic!("упал"));
        assert!(thread.join().is_err());
        assert_eq!(spawn("тест", || 7).join().unwrap(), 7);
    }
}
