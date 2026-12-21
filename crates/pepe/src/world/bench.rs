//! Окно без дисплея для инструмента замеров (`pepe --measure`): исполнитель над настоящим
//! краем, взятые работы - потокам полос, итога можно ждать со сроком.

use std::{path::PathBuf, sync::Arc, time::Duration};

use super::{Edge, Wake, lanes::Lanes};
use crate::exec::{Exec, view::WindowView};

pub struct Bench {
    pub exec: Exec,
    pub edge: Arc<Edge>,
    lanes: Lanes,
    /// Работ отдано полосам и не вернулось.
    pending: usize,
}

impl Bench {
    /// Проект `root`, каталог состояния `state`, окно `view`.
    pub fn new(root: PathBuf, state: PathBuf, view: WindowView) -> Self {
        let wake: Wake = Arc::new(|| {});
        let edge = Arc::new(Edge::new(Some(state), wake.clone()));
        let mut exec = Exec::new(edge.clone(), root, view, false);
        exec.start();

        Bench {
            exec,
            lanes: Lanes::new(edge.clone(), wake),
            edge,
            pending: 0,
        }
    }

    /// Работы, взятые исполнителем, - потокам полос.
    pub fn give(&mut self) {
        let works = self.exec.take_works();
        self.pending += works.len();
        works.into_iter().for_each(|work| self.lanes.start(work));
    }

    /// Готовый итог - исполнителю; `false` - готового нет.
    pub fn take(&mut self) -> bool {
        let Some(finished) = self.lanes.ready() else {
            return false;
        };
        self.pending -= 1;
        self.exec.work_finished(finished);

        true
    }

    /// Ждёт итога не дольше `limit` и отдаёт его исполнителю; `false` - не дождались.
    pub fn wait(&mut self, limit: Duration) -> bool {
        let Some(finished) = self.lanes.wait_for(limit) else {
            return false;
        };
        self.pending -= 1;
        self.exec.work_finished(finished);

        true
    }

    /// Сколько работ у полос.
    pub fn pending(&self) -> usize {
        self.pending
    }
}
