//! Окно без дисплея для замеров (`pepe --measure`): исполнитель, настоящая система и потоки работ.
//! Итога работы можно ждать со сроком.

use std::{path::PathBuf, sync::Arc, time::Duration};

use super::{RealSystem, WakeFn, worker_threads::WorkerThreads};
use crate::exec::{Exec, view::WindowView, work::FinishedWork};

pub struct HeadlessWindow {
    pub exec: Exec,
    pub system: Arc<RealSystem>,
    workers: WorkerThreads,
    /// Сколько работ начато и ещё не закончено.
    pending_count: usize,
}

impl HeadlessWindow {
    /// `state` - каталог состояния.
    pub fn new(root: PathBuf, state: PathBuf, view: WindowView) -> Self {
        let wake: WakeFn = Arc::new(|| {});
        let system = Arc::new(RealSystem::new(Some(state), wake.clone()));
        let mut exec = Exec::new(system.clone(), root, view, false);
        exec.start();

        HeadlessWindow {
            exec,
            workers: WorkerThreads::new(system.clone(), wake),
            system,
            pending_count: 0,
        }
    }

    /// Запускает работы, которые исполнитель взял из очередей.
    pub fn start_works(&mut self) {
        let works = self.exec.take_works();
        self.pending_count += works.len();
        works.into_iter().for_each(|work| self.workers.start(work));
    }

    /// Отдаёт исполнителю готовый итог одной работы; `false` - готовых нет.
    pub fn deliver_finished(&mut self) -> bool {
        let Some(finished_work) = self.workers.try_finished() else {
            return false;
        };
        self.deliver(finished_work);

        true
    }

    /// Ждёт итога одной работы не дольше `limit` и отдаёт его исполнителю; `false` - не дождался.
    pub fn wait(&mut self, limit: Duration) -> bool {
        let Some(finished_work) = self.wait_finished(limit) else {
            return false;
        };
        self.deliver(finished_work);

        true
    }

    /// Ждёт итога одной работы не дольше `limit`; исполнителю его отдаёт `deliver`.
    pub fn wait_finished(&mut self, limit: Duration) -> Option<FinishedWork> {
        self.workers.wait_for(limit)
    }

    pub fn deliver(&mut self, finished_work: FinishedWork) {
        self.pending_count -= 1;
        self.exec.work_finished(finished_work);
    }

    pub fn pending_count(&self) -> usize {
        self.pending_count
    }
}

impl Drop for HeadlessWindow {
    /// Останавливает серверы языка и чаты, как закрытое окно.
    fn drop(&mut self) {
        self.system.close();
    }
}
