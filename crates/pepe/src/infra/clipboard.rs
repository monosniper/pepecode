//! Буфер обмена Wayland в отдельном потоке: запись, чтение по запросу и остановка до закрытия
//! дисплея.

use std::{
    ffi::c_void,
    sync::mpsc::{self, Sender},
    time::Duration,
};

/// Время, которое при выходе даётся потоку буфера обмена на завершение.
const STOP: Duration = Duration::from_millis(500);
/// Ответы библиотеки, означающие "вставлять нечего", а не поломку.
#[cfg(not(test))]
const NOTHING: [&str; 2] = ["selection is empty", "supported mime-type is not found"];
/// Поток буфера кончился или дисплея ещё нет.
#[cfg(not(test))]
const GONE: &str = "clipboard thread is gone or has no display";

/// Итог чтения буфера: текст, `None`, если вставлять нечего, либо текст ошибки.
pub type PasteResult = Result<Option<String>, String>;

#[cfg_attr(test, allow(dead_code))]
enum Request {
    /// Окно открыто: буфер обмена его дисплея.
    Attach(smithay_clipboard::Clipboard),
    Copy(String),
    Paste(Sender<PasteResult>),
    /// Остановиться, отпустив дисплей, и ответить.
    Stop(Sender<()>),
}

/// Буфер обмена в отдельном потоке: чтение ждёт программу, которая держит текст, и не должно
/// задерживать окно. В тестах потока нет: записанное лежит в памяти.
pub struct Clipboard {
    requests: Sender<Request>,
    #[cfg(test)]
    text: Option<String>,
}

impl std::fmt::Debug for Clipboard {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        #[cfg(test)]
        return write!(f, "Clipboard({:?})", self.text);
        #[cfg(not(test))]
        f.write_str("Clipboard")
    }
}

impl Default for Clipboard {
    /// Поток ждёт дисплея (`Link::attach`); до него вставлять нечего, запись теряется.
    fn default() -> Self {
        let (requests, queue) = mpsc::channel();
        #[cfg(test)]
        drop(queue);
        #[cfg(not(test))]
        crate::infra::guard::spawn("буфер обмена", move || serve(queue));

        Self {
            requests,
            #[cfg(test)]
            text: None,
        }
    }
}

impl Clipboard {
    pub fn copy(&mut self, text: String) {
        #[cfg(test)]
        {
            self.text = Some(text.clone());
        }
        let _ = self.requests.send(Request::Copy(text));
    }

    /// Чтение буфера для фонового потока.
    pub fn reader(&self) -> Reader {
        Reader {
            #[cfg(not(test))]
            requests: self.requests.clone(),
            #[cfg(test)]
            text: self.text.clone(),
        }
    }

    /// Доступ окна к потоку: дисплей и остановка.
    pub fn link(&self) -> Link {
        Link(self.requests.clone())
    }

    /// Записанное в буфер в тестах.
    #[cfg(test)]
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }
}

impl Drop for Clipboard {
    /// Поток, переживший дисплей, недопустим: не остановился в срок - процесс обрывается.
    fn drop(&mut self) {
        if !stop(&self.requests) {
            std::process::abort();
        }
    }
}

/// Чтение буфера: ответ потока буфера на запрос вставки.
pub struct Reader {
    #[cfg(not(test))]
    requests: Sender<Request>,
    #[cfg(test)]
    text: Option<String>,
}

impl Reader {
    pub fn read(self) -> PasteResult {
        #[cfg(test)]
        return Ok(self.text);
        #[cfg(not(test))]
        {
            let (reply, pasted) = mpsc::channel();
            if self.requests.send(Request::Paste(reply)).is_err() {
                return Err(GONE.into());
            }

            pasted.recv().unwrap_or_else(|_| Err(GONE.into()))
        }
    }
}

/// Доступ окна к потоку буфера.
pub struct Link(Sender<Request>);

impl Link {
    /// # Safety
    ///
    /// `display` - указатель на `wl_display`, который остаётся действительным, пока `stop`
    /// не вернёт `true`. Если поток не остановился, `drop` буфера обрывает процесс.
    pub unsafe fn attach(&self, display: *mut c_void) {
        // SAFETY: требование к `display` передано вызывающему.
        let clipboard = unsafe { smithay_clipboard::Clipboard::new(display) };
        let _ = self.0.send(Request::Attach(clipboard));
    }

    /// Останавливает поток. `false` - поток не завершился в срок: чтение ждёт зависшую программу,
    /// и соединение с дисплеем закрывать нельзя.
    pub fn stop(&self) -> bool {
        stop(&self.0)
    }
}

fn stop(requests: &Sender<Request>) -> bool {
    let (done, stopped) = mpsc::channel();
    if requests.send(Request::Stop(done)).is_err() {
        return true;
    }

    stopped.recv_timeout(STOP).is_ok()
}

/// Тело потока: запросы по порядку до остановки или конца очереди.
#[cfg(not(test))]
fn serve(queue: mpsc::Receiver<Request>) {
    let mut clipboard = None;
    for request in queue {
        match request {
            Request::Attach(attached) => clipboard = Some(attached),
            Request::Copy(text) => {
                if let Some(clipboard) = &clipboard {
                    clipboard.store(text);
                }
            }
            Request::Paste(reply) => {
                let pasted = match clipboard.as_ref().map(smithay_clipboard::Clipboard::load) {
                    None => Err(GONE.into()),
                    Some(Ok(text)) => Ok(Some(text)),
                    Some(Err(error)) if NOTHING.contains(&error.to_string().as_str()) => Ok(None),
                    Some(Err(error)) => Err(error.to_string()),
                };
                let _ = reply.send(pasted);
            }
            Request::Stop(done) => {
                drop(clipboard.take());
                let _ = done.send(());
                return;
            }
        }
    }
}
