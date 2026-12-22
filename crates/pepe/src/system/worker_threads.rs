//! Потоки очередей работ: каждой взятой работе - свой, итог - исполнителю.

use std::{
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
    thread::Builder,
};

use super::{System, WakeFn};
use crate::exec::work::{FinishedWork, RunnableWork};

pub(super) struct WorkerThreads {
    system: Arc<dyn System>,
    wake: WakeFn,
    done: Sender<FinishedWork>,
    finished: Receiver<FinishedWork>,
}

impl WorkerThreads {
    pub(super) fn new(system: Arc<dyn System>, wake: WakeFn) -> Self {
        let (done, finished) = mpsc::channel();

        WorkerThreads {
            system,
            wake,
            done,
            finished,
        }
    }

    /// Исполняет работу своим потоком; потока не дали - здесь же: пропавшая работа держала бы
    /// очередь работ и окно.
    pub(super) fn start(&self, work: RunnableWork) {
        let name = format!("{:?}", work.queue());
        let work = Arc::new(Mutex::new(Some(work)));
        let (system, done, wake) = (self.system.clone(), self.done.clone(), self.wake.clone());
        let run = move || {
            let taken = work.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(taken) = taken {
                // Цикла нет: слушать некому.
                let _ = done.send(taken.run(&*system));
                wake();
            }
        };
        if let Err(error) = Builder::new().name(name).spawn(run.clone()) {
            log!("поток не запущен: {error}");
            run();
        }
    }

    /// Итог, если он уже есть.
    pub(super) fn try_finished(&self) -> Option<FinishedWork> {
        self.finished.try_recv().ok()
    }

    /// Ждёт итога.
    pub(super) fn wait(&self) -> Option<FinishedWork> {
        self.finished.recv().ok()
    }

    /// Ждёт итога не дольше `limit`.
    #[cfg(feature = "measure")]
    pub(super) fn wait_for(&self, limit: std::time::Duration) -> Option<FinishedWork> {
        self.finished.recv_timeout(limit).ok()
    }
}
