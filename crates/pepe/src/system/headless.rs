//! Окно без дисплея для замеров (`pepe --measure`): исполнитель, настоящая система и потоки работ.
//! Итога работы можно ждать со сроком.

use std::{path::PathBuf, sync::Arc, time::Duration};

use super::{RealSystem, WakeFn, worker_threads::WorkerThreads};
use crate::exec::{Exec, view::WindowView};

pub struct HeadlessWindow {
    pub exec: Exec,
    pub system: Arc<RealSystem>,
    workers: WorkerThreads,
    /// Сколько работ начато и ещё не закончено.
    pending: usize,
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
            pending: 0,
        }
    }

    /// Запускает работы, которые исполнитель взял из очередей.
    pub fn start_works(&mut self) {
        let works = self.exec.take_works();
        self.pending += works.len();
        works.into_iter().for_each(|work| self.workers.start(work));
    }

    /// Отдаёт исполнителю готовый итог одной работы; `false` - готовых нет.
    pub fn deliver_finished(&mut self) -> bool {
        let Some(finished) = self.workers.try_finished() else {
            return false;
        };
        self.pending -= 1;
        self.exec.work_finished(finished);

        true
    }

    /// Ждёт итога одной работы не дольше `limit` и отдаёт его исполнителю; `false` - не дождался.
    pub fn wait(&mut self, limit: Duration) -> bool {
        let Some(finished) = self.workers.wait_for(limit) else {
            return false;
        };
        self.pending -= 1;
        self.exec.work_finished(finished);

        true
    }

    pub fn pending(&self) -> usize {
        self.pending
    }
}

impl Drop for HeadlessWindow {
    /// Останавливает серверы языка и чаты, как закрытое окно.
    fn drop(&mut self) {
        self.system.close();
    }
}
