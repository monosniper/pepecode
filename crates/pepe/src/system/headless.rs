//! Окно без дисплея для инструмента замеров (`pepe --measure`): исполнитель над настоящей
//! системой, взятые работы - потокам очередей работ, итога можно ждать со сроком.

use std::{path::PathBuf, sync::Arc, time::Duration};

use super::{RealSystem, WakeFn, worker_threads::WorkerThreads};
use crate::exec::{Exec, view::WindowView};

pub struct HeadlessWindow {
    pub exec: Exec,
    pub system: Arc<RealSystem>,
    workers: WorkerThreads,
    /// Работ отдано очередям работ и не вернулось.
    pending: usize,
}

impl HeadlessWindow {
    /// Проект `root`, каталог состояния `state`, окно `view`.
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

    /// Работы, взятые исполнителем, - потокам очередей работ.
    pub fn start_works(&mut self) {
        let works = self.exec.take_works();
        self.pending += works.len();
        works.into_iter().for_each(|work| self.workers.start(work));
    }

    /// Готовый итог - исполнителю; `false` - готового нет.
    pub fn deliver_finished(&mut self) -> bool {
        let Some(finished) = self.workers.try_finished() else {
            return false;
        };
        self.pending -= 1;
        self.exec.work_finished(finished);

        true
    }

    /// Ждёт итога не дольше `limit` и отдаёт его исполнителю; `false` - не дождались.
    pub fn wait(&mut self, limit: Duration) -> bool {
        let Some(finished) = self.workers.wait_for(limit) else {
            return false;
        };
        self.pending -= 1;
        self.exec.work_finished(finished);

        true
    }

    /// Сколько работ у очередей работ.
    pub fn pending(&self) -> usize {
        self.pending
    }
}
