//! Буфер обмена Wayland в отдельном потоке.

use std::{
    ffi::c_void,
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};

use crate::infra::proxy::Proxy;

/// Время, которое при выходе даётся потоку буфера обмена на завершение.
const STOP: Duration = Duration::from_millis(500);
/// Ответы библиотеки, означающие "вставлять нечего", а не поломку.
const NOTHING: [&str; 2] = ["selection is empty", "supported mime-type is not found"];

/// Ответ на запрос вставки: текст, `None`, если вставлять нечего, либо текст ошибки.
pub type PasteResult = Result<Option<String>, String>;

pub(crate) enum Request {
    Copy(String),
    Paste,
}

/// Буфер обмена в отдельном потоке: чтение ждёт программу, которая держит текст,
/// и не должно задерживать окно. На каждый запрос вставки приходит один итог `PasteReply`.
pub struct Clipboard {
    /// `None` после остановки.
    requests: Option<Sender<Request>>,
    stopped: Receiver<()>,
    finished: bool,
}

impl std::fmt::Debug for Clipboard {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Clipboard")
    }
}

impl Clipboard {
    /// # Safety
    ///
    /// `display` - указатель на `wl_display`, который остаётся действительным, пока `stop`
    /// не вернёт `true`. Если поток не остановился, `drop` обрывает процесс.
    pub unsafe fn new(display: *mut c_void, proxy: Proxy<PasteResult>) -> Self {
        // SAFETY: требование к `display` передано вызывающему.
        let clipboard = unsafe { smithay_clipboard::Clipboard::new(display) };
        let (requests, queue) = mpsc::channel();
        let (stop, stopped) = mpsc::channel();
        crate::infra::guard::spawn("буфер обмена", move || {
            for request in queue {
                match request {
                    Request::Copy(text) => clipboard.store(text),
                    Request::Paste => {
                        let pasted = match clipboard.load() {
                            Ok(text) => Ok(Some(text)),
                            Err(error) if NOTHING.contains(&error.to_string().as_str()) => Ok(None),
                            Err(error) => Err(error.to_string()),
                        };
                        let _ = proxy.send_event(pasted);
                    }
                }
            }
            drop(clipboard);
            let _ = stop.send(());
        });

        Self {
            requests: Some(requests),
            stopped,
            finished: false,
        }
    }

    /// Буфер обмена без дисплея: запросы уходят в возвращённую очередь.
    #[cfg(test)]
    pub(crate) fn headless() -> (Self, Receiver<Request>) {
        let (requests, queue) = mpsc::channel();
        let (stop, stopped) = mpsc::channel();
        let _ = stop.send(());
        let clipboard = Self {
            requests: Some(requests),
            stopped,
            finished: false,
        };

        (clipboard, queue)
    }

    pub fn copy(&self, text: String) {
        self.send(Request::Copy(text));
    }

    pub fn paste(&self) {
        self.send(Request::Paste);
    }

    /// Останавливает поток. `false` - поток не завершился в срок: чтение ждёт зависшую программу,
    /// и соединение с дисплеем закрывать нельзя.
    pub fn stop(&mut self) -> bool {
        if self.requests.take().is_some() {
            self.finished = self.stopped.recv_timeout(STOP).is_ok();
        }

        self.finished
    }

    fn send(&self, request: Request) {
        if let Some(requests) = &self.requests {
            let _ = requests.send(request);
        }
    }
}

impl Drop for Clipboard {
    /// Сюда без вызова `stop` приводит только паника: поток, переживший дисплей, недопустим.
    fn drop(&mut self) {
        if !self.stop() {
            std::process::abort();
        }
    }
}
