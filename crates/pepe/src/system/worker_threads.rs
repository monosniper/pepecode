//! Потоки работ: каждая работа идёт в своём потоке, а итог забирает цикл окна.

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
    finished_sender: Sender<FinishedWork>,
    finished_works: Receiver<FinishedWork>,
}

impl WorkerThreads {
    pub(super) fn new(system: Arc<dyn System>, wake: WakeFn) -> Self {
        let (finished_sender, finished_works) = mpsc::channel();

        WorkerThreads {
            system,
            wake,
            finished_sender,
            finished_works,
        }
    }

    /// Исполняет работу в новом потоке. Если его не создать, исполняет здесь же: пропавшая работа
    /// навсегда заняла бы очередь и не дала бы окну закрыться.
    pub(super) fn start(&self, work: RunnableWork) {
        let name = format!("{:?}", work.queue());
        let shared_work = Arc::new(Mutex::new(Some(work)));
        let (system, finished_sender, wake) = (
            self.system.clone(),
            self.finished_sender.clone(),
            self.wake.clone(),
        );
        let run = move || {
            let work = shared_work
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(work) = work {
                // Ошибка значит, что цикла окна уже нет.
                let _ = finished_sender.send(work.run(&*system));
                wake();
            }
        };
        if let Err(error) = Builder::new().name(name).spawn(run.clone()) {
            log!("поток не запущен: {error}");
            run();
        }
    }

    pub(super) fn try_finished(&self) -> Option<FinishedWork> {
        self.finished_works.try_recv().ok()
    }

    pub(super) fn wait(&self) -> Option<FinishedWork> {
        self.finished_works.recv().ok()
    }

    #[cfg(feature = "measure")]
    pub(super) fn wait_for(&self, limit: std::time::Duration) -> Option<FinishedWork> {
        self.finished_works.recv_timeout(limit).ok()
    }
}
