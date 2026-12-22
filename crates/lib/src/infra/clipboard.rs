//! Буфер обмена Wayland в отдельном потоке: запись, чтение по запросу и остановка до закрытия
//! дисплея.

use std::{
    ffi::c_void,
    sync::mpsc::{self, Sender},
    time::Duration,
};

/// Время, которое при выходе даётся потоку буфера обмена на завершение.
const STOP: Duration = Duration::from_millis(500);
/// Ответы библиотеки, означающие "вставлять нечего", а не ошибку.
#[cfg(not(feature = "tests"))]
const EMPTY_ANSWERS: [&str; 2] = ["selection is empty", "supported mime-type is not found"];
/// Поток буфера кончился или дисплея ещё нет.
#[cfg(not(feature = "tests"))]
const THREAD_GONE: &str = "clipboard thread is gone or has no display";

/// Итог чтения буфера: текст, `None`, если вставлять нечего, либо текст ошибки.
pub type PasteResult = Result<Option<String>, String>;

#[cfg_attr(feature = "tests", allow(dead_code))]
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
    #[cfg(feature = "tests")]
    text: Option<String>,
}

impl std::fmt::Debug for Clipboard {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        #[cfg(feature = "tests")]
        return write!(f, "Clipboard({:?})", self.text);
        #[cfg(not(feature = "tests"))]
        f.write_str("Clipboard")
    }
}

impl Default for Clipboard {
    /// Поток ждёт дисплея (`ClipboardHandle::attach`); до него вставлять нечего, запись теряется.
    fn default() -> Self {
        let (requests, queue) = mpsc::channel();
        #[cfg(feature = "tests")]
        drop(queue);
        #[cfg(not(feature = "tests"))]
        crate::infra::panics::spawn("буфер обмена", move || serve(queue));

        Self {
            requests,
            #[cfg(feature = "tests")]
            text: None,
        }
    }
}

impl Clipboard {
    pub fn copy(&mut self, text: String) {
        #[cfg(feature = "tests")]
        {
            self.text = Some(text.clone());
        }
        let _ = self.requests.send(Request::Copy(text));
    }

    /// Чтение буфера для фонового потока: просьба встаёт в очередь сразу, ответа ждёт поток.
    pub fn reader(&self) -> PendingClipboardRead {
        PendingClipboardRead {
            #[cfg(not(feature = "tests"))]
            pasted: {
                let (reply, pasted) = mpsc::channel();
                let _ = self.requests.send(Request::Paste(reply));

                pasted
            },
            #[cfg(feature = "tests")]
            text: self.text.clone(),
        }
    }

    /// Доступ окна к потоку: дисплей и остановка.
    pub fn link(&self) -> ClipboardHandle {
        ClipboardHandle(self.requests.clone())
    }

    /// Записанное в буфер в тестах.
    #[cfg(feature = "tests")]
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
pub struct PendingClipboardRead {
    #[cfg(not(feature = "tests"))]
    pasted: mpsc::Receiver<PasteResult>,
    #[cfg(feature = "tests")]
    text: Option<String>,
}

impl PendingClipboardRead {
    pub fn read(self) -> PasteResult {
        #[cfg(feature = "tests")]
        return Ok(self.text);
        #[cfg(not(feature = "tests"))]
        self.pasted
            .recv()
            .unwrap_or_else(|_| Err(THREAD_GONE.into()))
    }
}

/// Доступ окна к потоку буфера.
pub struct ClipboardHandle(Sender<Request>);

impl ClipboardHandle {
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
#[cfg(not(feature = "tests"))]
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
                    None => Err(THREAD_GONE.into()),
                    Some(Ok(text)) => Ok(Some(text)),
                    Some(Err(error)) if EMPTY_ANSWERS.contains(&error.to_string().as_str()) => {
                        Ok(None)
                    }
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
