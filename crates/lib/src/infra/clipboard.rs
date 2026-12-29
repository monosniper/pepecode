//! Буфер обмена Wayland, который обслуживают отдельные потоки: один пишет, другой читает по запросу.
//! Они останавливаются до закрытия дисплея.

use std::{
    ffi::c_void,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

use crate::text::{Phrase, UiText, t};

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
        crate::infra::panics::spawn("буфер обмена", move || {
            serve(queue, PASTE_TIMEOUT)
        });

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
            crate::log!("поток буфера обмена не остановился в срок");
            crate::infra::log::flush();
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
/// поток: пока чтение ждёт чужую программу, запись идёт. Если оно длится дольше `read_limit`, новым
/// чтениям сразу отказывают, а до того они ждут своей очереди.
#[cfg_attr(feature = "tests", allow(dead_code))]
fn serve(queue: mpsc::Receiver<Request>, read_limit: Duration) {
    type Read = (Arc<dyn DisplayClipboard>, Sender<PasteResult>);
    let (reads, read_queue) = mpsc::channel::<Read>();
    // Когда началось нынешнее чтение.
    let read_start = Arc::new(Mutex::new(None::<Instant>));
    let set_read_start = {
        let read_start = Arc::clone(&read_start);

        move |start| *read_start.lock().unwrap_or_else(PoisonError::into_inner) = start
    };
    let is_read_stuck = || {
        let read_start = read_start.lock().unwrap_or_else(PoisonError::into_inner);

        read_start.is_some_and(|start| start.elapsed() >= read_limit)
    };
    let reader = crate::infra::panics::spawn("чтение буфера обмена", move || {
        for (clipboard, reply) in read_queue {
            set_read_start(Some(Instant::now()));
            let result = clipboard.load();
            set_read_start(None);
            let _ = reply.send(result);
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
                    Some(_) if is_read_stuck() => {
                        reply.send(Err(t(UiText::LastPasteWaits).into())).is_ok()
                    }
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
    use super::*;

    /// Буфер, текст которого держит зависшая программа: чтение ждёт, пока не придёт `answer`.
    struct StuckClipboard {
        store_sender: Sender<String>,
        /// Весть о начале чтения.
        start_sender: Sender<()>,
        answer: Mutex<mpsc::Receiver<String>>,
    }

    impl DisplayClipboard for StuckClipboard {
        fn store(&self, text: String) {
            self.store_sender.send(text).unwrap();
        }

        fn load(&self) -> PasteResult {
            let answer = self.answer.lock().unwrap();
            self.start_sender.send(()).unwrap();

            Ok(answer.recv().ok())
        }
    }

    const LIMIT: Duration = Duration::from_secs(10);

    /// Поток буфера с пределом чтения `read_limit`, подключённый к зависшему буферу.
    struct Bench {
        requests: Sender<Request>,
        server: std::thread::JoinHandle<()>,
        stored_texts: mpsc::Receiver<String>,
        read_starts: mpsc::Receiver<()>,
        answer: Sender<String>,
    }

    impl Bench {
        fn new(read_limit: Duration) -> Self {
            let (requests, queue) = mpsc::channel();
            let server = std::thread::spawn(move || serve(queue, read_limit));
            let (store_sender, stored_texts) = mpsc::channel();
            let (start_sender, read_starts) = mpsc::channel();
            let (answer, answers) = mpsc::channel();
            let clipboard = StuckClipboard {
                store_sender,
                start_sender,
                answer: Mutex::new(answers),
            };
            requests.send(Request::Attach(Arc::new(clipboard))).unwrap();

            Self {
                requests,
                server,
                stored_texts,
                read_starts,
                answer,
            }
        }

        fn paste(&self) -> mpsc::Receiver<PasteResult> {
            let (reply, paste_results) = mpsc::channel();
            self.requests.send(Request::Paste(reply)).unwrap();

            paste_results
        }
    }

    #[test]
    fn paste_during_a_stuck_read_is_refused_at_once() {
        let bench = Bench::new(Duration::ZERO);
        let first_paste = bench.paste();
        bench.read_starts.recv_timeout(LIMIT).unwrap();
        let refusal = wait_for_paste(&bench.paste(), LIMIT);
        assert_eq!(refusal, Err(t(UiText::LastPasteWaits).into()));
        bench.answer.send("чужой".into()).unwrap();
        assert_eq!(
            wait_for_paste(&first_paste, LIMIT),
            Ok(Some("чужой".into()))
        );
        // Чтение кончилось, и буфер снова читается.
        let next_paste = bench.paste();
        bench.answer.send("новый".into()).unwrap();
        assert_eq!(wait_for_paste(&next_paste, LIMIT), Ok(Some("новый".into())));
        assert_eq!(stop(&bench.requests), StopOutcome::Stopped);
        bench.server.join().unwrap();
    }

    #[test]
    fn pastes_in_a_row_are_answered_in_order() {
        let bench = Bench::new(LIMIT);
        let first_paste = bench.paste();
        bench.read_starts.recv_timeout(LIMIT).unwrap();
        let second_paste = bench.paste();
        for text in ["первый", "второй"] {
            bench.answer.send(text.into()).unwrap();
        }
        assert_eq!(
            wait_for_paste(&first_paste, LIMIT),
            Ok(Some("первый".into()))
        );
        assert_eq!(
            wait_for_paste(&second_paste, LIMIT),
            Ok(Some("второй".into()))
        );
        assert_eq!(stop(&bench.requests), StopOutcome::Stopped);
        bench.server.join().unwrap();
    }

    #[test]
    fn copy_does_not_wait_for_a_stuck_read_and_the_read_has_a_limit() {
        let bench = Bench::new(LIMIT);
        let paste_result = bench.paste();
        bench.requests.send(Request::Copy("мой".into())).unwrap();
        assert_eq!(bench.stored_texts.recv_timeout(LIMIT), Ok("мой".into()));
        let refusal = wait_for_paste(&paste_result, Duration::from_millis(20));
        assert_eq!(refusal, Err("нет ответа за 0.02 с".into()));
        assert_eq!(stop(&bench.requests), StopOutcome::TimedOut);
        bench.answer.send("чужой".into()).unwrap();
        assert_eq!(
            wait_for_paste(&paste_result, LIMIT),
            Ok(Some("чужой".into()))
        );
        bench.server.join().unwrap();
        assert_eq!(stop(&bench.requests), StopOutcome::Stopped);
        assert_eq!(
            wait_for_paste(&paste_result, LIMIT),
            Err(THREAD_GONE.into())
        );
    }

    #[test]
    fn paste_without_a_display_is_refused() {
        let (requests, queue) = mpsc::channel();
        let server = std::thread::spawn(move || serve(queue, LIMIT));
        let (reply, paste_results) = mpsc::channel();
        requests.send(Request::Paste(reply)).unwrap();
        let refusal = wait_for_paste(&paste_results, LIMIT);
        assert_eq!(refusal, Err(THREAD_GONE.into()));
        assert_eq!(stop(&requests), StopOutcome::Stopped);
        server.join().unwrap();
    }
}
