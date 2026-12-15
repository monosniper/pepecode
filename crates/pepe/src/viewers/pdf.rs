//! PDF во вкладке: страницы друг под другом во всю ширину. Документ разбирает и страницы рисует
//! hayro в отдельном потоке на каждый файл; UI держит только размеры страниц и готовые картинки
//! видимых.

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
};

use hayro::RenderCache;
use pepe_lib::viewers::pdf::{draw, parse};

use crate::app::Reply;
use crate::viewers::{
    Viewers,
    msg::{Job, ViewersMsg},
};

/// Открытый документ: размеры страниц в пунктах и просьбы его потоку отрисовки.
#[derive(Debug)]
pub struct Document {
    pub pages: Vec<(f32, f32)>,
    pub pager: Pager,
}

/// Очередь просьб потоку отрисовки и то, что нужно экрану сейчас: поток рисует только это.
pub struct Pager {
    jobs: Sender<Job>,
    wanted: Arc<Mutex<HashSet<Job>>>,
}

/// Конец очереди просьб у потока отрисовки.
pub struct Queue {
    jobs: Receiver<Job>,
    wanted: Arc<Mutex<HashSet<Job>>>,
}

impl std::fmt::Debug for Pager {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Pager").finish_non_exhaustive()
    }
}

/// Очередь просьб: её конец уходит потоку, `Pager` остаётся у вида.
pub fn pager() -> (Pager, Queue) {
    let (jobs, queue) = mpsc::channel::<Job>();
    let wanted = Arc::new(Mutex::new(HashSet::new()));
    let still = Arc::clone(&wanted);

    (
        Pager { jobs, wanted },
        Queue {
            jobs: queue,
            wanted: still,
        },
    )
}

impl Pager {
    /// Просит нарисовать страницу: придёт `PdfPage`, если к тому времени она ещё нужна (`want`).
    pub fn ask(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Просьбы, нужные экрану: прочие поток пропускает.
    pub fn want(&self, wanted: HashSet<Job>) {
        if let Ok(mut now) = self.wanted.lock() {
            *now = wanted;
        }
    }
}

impl Drop for Pager {
    /// Вкладка закрыта: поток не дорисовывает очередь.
    fn drop(&mut self) {
        self.want(HashSet::new());
    }
}

/// Разбирает файл `path` (`PdfOpened` с номером чтения `read`) и рисует его страницы по
/// просьбам из `queue` (`PdfPage`), пока очередь жива. Вызывать не из UI-потока.
pub fn read(path: PathBuf, read: u64, queue: Queue, reply: Reply<Viewers>) {
    let (pdf, pages) = match parse(&path) {
        Ok(parsed) => parsed,
        Err(error) => {
            let pages = Err(error);
            return reply.last(ViewersMsg::PdfOpened { path, read, pages });
        }
    };
    let pages = Ok(pages);
    reply.send(ViewersMsg::PdfOpened {
        path: path.clone(),
        read,
        pages,
    });
    let cache = RenderCache::new();
    // Свежие просьбы первыми, и только те, что экрану ещё нужны.
    let merge =
        |jobs| crate::infra::work_queue::newest_first(jobs, |one: &Job, other: &Job| one == other);
    crate::infra::work_queue::serve(&queue.jobs, merge, |job| {
        let needed = (queue.wanted.lock()).is_ok_and(|wanted| wanted.contains(&job));
        let picture = needed
            .then(|| draw(&pdf, &cache, job.page, job.width))
            .flatten();
        if let Some(picture) = picture {
            let (path, picture) = (path.clone(), Arc::new(picture));
            reply.send(ViewersMsg::PdfPage { path, job, picture });
        }

        Ok(())
    });
    reply.end();
}
