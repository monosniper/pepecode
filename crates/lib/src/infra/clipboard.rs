//! Буфер обмена Wayland, который обслуживают отдельные потоки: один пишет, другой читает по запросу.
//! Они останавливаются до закрытия дисплея.

use std::{
    ffi::c_void,
    sync::{
        Arc,
        mpsc::{self, RecvTimeoutError, Sender},
    },
    time::Duration,
};

use crate::text::Phrase;

/// Сколько при выходе ждать завершения потока буфера обмена.
const STOP: Duration = Duration::from_millis(500);
/// Сколько вставка ждёт программу, которая держит текст.
#[cfg(not(feature = "tests"))]
const PASTE_TIMEOUT: Duration = Duration::from_secs(5);
/// Ответы библиотеки, означающие "вставлять нечего", а не ошибку.
const EMPTY_ANSWERS: [&str; 2] = ["selection is empty", "supported mime-type is not found"];
/// Поток буфера уже завершился или ещё не получил дисплей.
const THREAD_GONE: &str = "clipboard thread is gone or has no display";

/// Итог чтения буфера: текст, `None`, если вставлять нечего, или текст ошибки.
pub type PasteResult = Result<Option<String>, String>;

#[cfg_attr(feature = "tests", allow(dead_code))]
enum Request {
    /// Окно открыто: дальше работать с буфером обмена его дисплея.
    Attach(Arc<dyn DisplayClipboard>),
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
        wait_for_paste(&self.answer, PASTE_TIMEOUT)
    }
}

/// Чем кончилась остановка потока буфера.
#[derive(Debug, PartialEq)]
pub enum StopOutcome {
    Stopped,
    /// Потоки не завершились в срок: чтение ждёт зависшую программу.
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
        let clipboard = Arc::new(WaylandClipboard(clipboard));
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

/// Буфер обмена дисплея. `load` зовёт только один поток, а `store` - любой и во время `load`.
trait DisplayClipboard: Send + Sync {
    fn store(&self, text: String);
    /// Ждёт программу, которая держит текст.
    fn load(&self) -> PasteResult;
}

struct WaylandClipboard(smithay_clipboard::Clipboard);

// SAFETY: не `Sync` в нём только приёмник ответов, а его трогает один `load`, который по условию
// `DisplayClipboard` зовёт один поток; `store` лишь отправляет просьбу в канал.
unsafe impl Sync for WaylandClipboard {}

impl DisplayClipboard for WaylandClipboard {
    fn store(&self, text: String) {
        self.0.store(text);
    }

    fn load(&self) -> PasteResult {
        match self.0.load() {
            Ok(text) => Ok(Some(text)),
            Err(error) if EMPTY_ANSWERS.contains(&error.to_string().as_str()) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// Выполняет запросы по порядку, пока не придёт остановка или не кончится очередь. Читает отдельный
/// поток: пока чтение ждёт чужую программу, запись идёт.
#[cfg_attr(feature = "tests", allow(dead_code))]
fn serve(queue: mpsc::Receiver<Request>) {
    type Read = (Arc<dyn DisplayClipboard>, Sender<PasteResult>);
    let (reads, read_queue) = mpsc::channel::<Read>();
    let reader = crate::infra::panics::spawn("чтение буфера обмена", move || {
        for (clipboard, reply) in read_queue {
            let _ = reply.send(clipboard.load());
        }
    });
    let mut clipboard: Option<Arc<dyn DisplayClipboard>> = None;
    for request in queue {
        match request {
            Request::Attach(attached) => clipboard = Some(attached),
            Request::Copy(text) => {
                if let Some(clipboard) = &clipboard {
                    clipboard.store(text);
                }
            }
            Request::Paste(reply) => {
                let sent = match &clipboard {
                    Some(clipboard) => reads.send((Arc::clone(clipboard), reply)).is_ok(),
                    None => reply.send(Err(THREAD_GONE.into())).is_ok(),
                };
                if !sent {
                    crate::log!("буфер обмена: ответа на чтение не будет");
                }
            }
            Request::Stop(reply) => {
                // Дисплей свободен, когда кончилось и начатое чтение.
                drop((reads, clipboard.take()));
                let _ = reader.join();
                let _ = reply.send(());
                return;
            }
        }
    }
}

/// Ждёт ответа на чтение не дольше `limit`.
#[cfg_attr(feature = "tests", allow(dead_code))]
fn wait_for_paste(answer: &mpsc::Receiver<PasteResult>, limit: Duration) -> PasteResult {
    match answer.recv_timeout(limit) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => Err(Phrase::NoAnswerIn(&limit.as_secs_f64()).to_string()),
        Err(RecvTimeoutError::Disconnected) => Err(THREAD_GONE.into()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// Буфер, текст которого держит зависшая программа: чтение ждёт, пока не придёт `answer`.
    struct StuckClipboard {
        stored: Sender<String>,
        answer: Mutex<mpsc::Receiver<String>>,
    }

    impl DisplayClipboard for StuckClipboard {
        fn store(&self, text: String) {
            self.stored.send(text).unwrap();
        }

        fn load(&self) -> PasteResult {
            let answer = self.answer.lock().unwrap();

            Ok(answer.recv().ok())
        }
    }

    #[test]
    fn copy_does_not_wait_for_a_stuck_read_and_the_read_has_a_limit() {
        let (requests, queue) = mpsc::channel();
        let server = std::thread::spawn(move || serve(queue));
        let ((stored, stored_texts), (answer, answers)) = (mpsc::channel(), mpsc::channel());
        let clipboard = StuckClipboard {
            stored,
            answer: Mutex::new(answers),
        };
        requests.send(Request::Attach(Arc::new(clipboard))).unwrap();
        let (reply, pasted) = mpsc::channel();
        requests.send(Request::Paste(reply)).unwrap();
        requests.send(Request::Copy("мой".into())).unwrap();
        let limit = Duration::from_secs(10);
        assert_eq!(stored_texts.recv_timeout(limit), Ok("мой".into()));
        let refusal = wait_for_paste(&pasted, Duration::from_millis(20));
        assert_eq!(refusal, Err("нет ответа за 0.02 с".into()));
        assert_eq!(stop(&requests), StopOutcome::TimedOut);
        answer.send("чужой".into()).unwrap();
        assert_eq!(wait_for_paste(&pasted, limit), Ok(Some("чужой".into())));
        server.join().unwrap();
        assert_eq!(stop(&requests), StopOutcome::Stopped);
        assert_eq!(wait_for_paste(&pasted, limit), Err(THREAD_GONE.into()));
    }

    #[test]
    fn paste_without_a_display_is_refused() {
        let (requests, queue) = mpsc::channel();
        let server = std::thread::spawn(move || serve(queue));
        let (reply, pasted) = mpsc::channel();
        requests.send(Request::Paste(reply)).unwrap();
        let refusal = wait_for_paste(&pasted, Duration::from_secs(10));
        assert_eq!(refusal, Err(THREAD_GONE.into()));
        assert_eq!(stop(&requests), StopOutcome::Stopped);
        server.join().unwrap();
    }
}
