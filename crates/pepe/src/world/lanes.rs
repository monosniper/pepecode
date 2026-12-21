//! Потоки полос: каждой взятой работе - свой, итог - исполнителю.

use std::{
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
    thread::Builder,
};

use super::{Wake, World};
use crate::exec::work::{FinishedWork, RunnableWork};

pub(super) struct Lanes {
    world: Arc<dyn World>,
    wake: Wake,
    done: Sender<FinishedWork>,
    finished: Receiver<FinishedWork>,
}

impl Lanes {
    pub(super) fn new(world: Arc<dyn World>, wake: Wake) -> Self {
        let (done, finished) = mpsc::channel();

        Lanes {
            world,
            wake,
            done,
            finished,
        }
    }

    /// Исполняет работу своим потоком; потока не дали - здесь же: пропавшая работа держала бы
    /// полосу и окно.
    pub(super) fn start(&self, work: RunnableWork) {
        let name = format!("{:?}", work.queue());
        let work = Arc::new(Mutex::new(Some(work)));
        let (world, done, wake) = (self.world.clone(), self.done.clone(), self.wake.clone());
        let run = move || {
            let taken = work.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(taken) = taken {
                // Цикла нет: слушать некому.
                let _ = done.send(taken.run(&*world));
                wake();
            }
        };
        if let Err(error) = Builder::new().name(name).spawn(run.clone()) {
            log!("поток не запущен: {error}");
            run();
        }
    }

    /// Итог, если он уже есть.
    pub(super) fn ready(&self) -> Option<FinishedWork> {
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
