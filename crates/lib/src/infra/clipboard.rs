//! Буфер обмена Wayland, который обслуживает отдельный поток: он пишет, читает по запросу и
//! останавливается до закрытия дисплея.

use std::{
    ffi::c_void,
    sync::mpsc::{self, Sender},
    time::Duration,
};

/// Сколько при выходе ждать завершения потока буфера обмена.
const STOP: Duration = Duration::from_millis(500);
/// Ответы библиотеки, означающие "вставлять нечего", а не ошибку.
#[cfg(not(feature = "tests"))]
const EMPTY_ANSWERS: [&str; 2] = ["selection is empty", "supported mime-type is not found"];
/// Поток буфера уже завершился или ещё не получил дисплей.
#[cfg(not(feature = "tests"))]
const THREAD_GONE: &str = "clipboard thread is gone or has no display";

/// Итог чтения буфера: текст, `None`, если вставлять нечего, или текст ошибки.
pub type PasteResult = Result<Option<String>, String>;

#[cfg_attr(feature = "tests", allow(dead_code))]
enum Request {
    /// Окно открыто: дальше работать с буфером обмена его дисплея.
    Attach(smithay_clipboard::Clipboard),
    Copy(String),
    Paste(Sender<PasteResult>),
    /// Отпустить дисплей, ответить и завершить поток.
    Stop(Sender<()>),
}

/// Буфер обмена в отдельном потоке: чтение ждёт программу, которая держит текст, и не должно
/// задерживать окно. В тестах потока нет, а записанный текст лежит в памяти.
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
    /// Запускает поток, который ждёт дисплея (`ClipboardHandle::attach`). До этого вставлять
    /// нечего, а запись теряется.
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

    /// Чтение буфера для фонового потока: запрос отправляется сразу, а ответа ждёт фоновый поток.
    pub fn reader(&self) -> PendingClipboardRead {
        PendingClipboardRead {
            #[cfg(not(feature = "tests"))]
            answer: {
                let (reply, answer) = mpsc::channel();
                let _ = self.requests.send(Request::Paste(reply));

                answer
            },
            #[cfg(feature = "tests")]
            text: self.text.clone(),
        }
    }

    /// Доступ к потоку для окна, которое передаёт ему дисплей и останавливает его.
    pub fn link(&self) -> ClipboardHandle {
        ClipboardHandle(self.requests.clone())
    }

    /// Текст, который тест записал в буфер.
    #[cfg(feature = "tests")]
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }
}

impl Drop for Clipboard {
    /// Поток не должен пережить дисплей: если он не остановился в срок, процесс обрывается.
    fn drop(&mut self) {
        if stop(&self.requests) == StopOutcome::TimedOut {
            std::process::abort();
        }
    }
}

/// Ожидаемый ответ потока буфера на запрос вставки.
pub struct PendingClipboardRead {
    #[cfg(not(feature = "tests"))]
    answer: mpsc::Receiver<PasteResult>,
    #[cfg(feature = "tests")]
    text: Option<String>,
}

impl PendingClipboardRead {
    pub fn read(self) -> PasteResult {
        #[cfg(feature = "tests")]
        return Ok(self.text);
        #[cfg(not(feature = "tests"))]
        self.answer
            .recv()
            .unwrap_or_else(|_| Err(THREAD_GONE.into()))
    }
}

/// Чем кончилась остановка потока буфера.
#[derive(Debug, PartialEq)]
pub enum StopOutcome {
    Stopped,
    /// Поток не завершился в срок: чтение ждёт зависшую программу.
    TimedOut,
}

/// Доступ окна к потоку буфера.
pub struct ClipboardHandle(Sender<Request>);

impl ClipboardHandle {
    /// # Safety
    ///
    /// `display` - указатель на `wl_display`, который остаётся действительным, пока `stop`
    /// не вернёт `StopOutcome::Stopped`. Если поток не остановился, `drop` буфера обрывает процесс.
    pub unsafe fn attach(&self, display: *mut c_void) {
        // SAFETY: требование к `display` выполняет вызывающий, так сказано в `# Safety`.
        let clipboard = unsafe { smithay_clipboard::Clipboard::new(display) };
        let _ = self.0.send(Request::Attach(clipboard));
    }

    /// Останавливает поток. Если он не завершился в срок, соединение с дисплеем закрывать нельзя.
    pub fn stop(&self) -> StopOutcome {
        stop(&self.0)
    }
}

fn stop(requests: &Sender<Request>) -> StopOutcome {
    let (reply, answer) = mpsc::channel();
    if requests.send(Request::Stop(reply)).is_err() {
        return StopOutcome::Stopped;
    }

    match answer.recv_timeout(STOP) {
        Ok(()) => StopOutcome::Stopped,
        Err(_) => StopOutcome::TimedOut,
    }
}

/// Выполняет запросы по порядку, пока не придёт остановка или не кончится очередь.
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
                let result = match clipboard.as_ref().map(smithay_clipboard::Clipboard::load) {
                    None => Err(THREAD_GONE.into()),
                    Some(Ok(text)) => Ok(Some(text)),
                    Some(Err(error)) if EMPTY_ANSWERS.contains(&error.to_string().as_str()) => {
                        Ok(None)
                    }
                    Some(Err(error)) => Err(error.to_string()),
                };
                let _ = reply.send(result);
            }
            Request::Stop(reply) => {
                drop(clipboard.take());
                let _ = reply.send(());
                return;
            }
        }
    }
}
