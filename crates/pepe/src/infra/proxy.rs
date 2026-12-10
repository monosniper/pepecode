//! Отправка итогов фоновых потоков в цикл событий окна. Модуль знает только тип своего итога:
//! окно переводит его в своё событие через `map`.

use std::sync::Arc;

/// Отправитель итогов `T` из фоновых потоков.
pub struct Proxy<T>(Arc<dyn Fn(T) -> Result<(), EventLoopClosed> + Send + Sync>);

impl<T> std::fmt::Debug for Proxy<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Proxy")
    }
}

/// Цикл событий завершён: итог некому принять.
#[derive(Debug)]
pub struct EventLoopClosed;

impl<T> Clone for Proxy<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: 'static> Proxy<T> {
    pub fn new(send: impl Fn(T) -> Result<(), EventLoopClosed> + Send + Sync + 'static) -> Self {
        Self(Arc::new(send))
    }

    pub fn send_event(&self, event: T) -> Result<(), EventLoopClosed> {
        (self.0)(event)
    }

    /// Отправитель итогов `U`: каждый переводится в `T` через `into`.
    pub fn map<U>(&self, into: impl Fn(U) -> T + Send + Sync + 'static) -> Proxy<U> {
        let proxy = self.clone();

        Proxy(Arc::new(move |event| proxy.send_event(into(event))))
    }

    /// Делает `work` в фоновом потоке и отправляет её итог.
    pub fn spawn(self, work: impl FnOnce() -> T + Send + 'static)
    where
        T: Send,
    {
        crate::infra::guard::spawn("фоновая работа", move || {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = self.send_event(work());
        });
    }
}
