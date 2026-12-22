//! Отправка итогов фоновых потоков в цикл событий окна. Модуль знает только тип самого итога, а в
//! событие окна его превращает функция, переданная в `new`.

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
}
