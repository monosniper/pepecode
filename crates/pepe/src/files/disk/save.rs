//! Фоновый поток очереди записей; сама запись - `pepe_lib::files::disk::save`.

use pepe_lib::files::disk::save::{Job, save, stamp};

use crate::app::Reply;
use crate::files::disk::{Disk, msg::DiskMsg};

/// Пишет файлы `jobs` в потоке очереди: отметку каждого записанного или отвергнутого файла
/// присылает `Stamp`, итог всех - `Written`.
pub(crate) fn write_files(jobs: Vec<Job>, reply: Reply<Disk>) {
    let written = (jobs.into_iter())
        .map(|job| {
            let path = job.snapshot.path().to_owned();
            let saved = save(&job);
            let stamp = stamp(&path);
            reply.send(DiskMsg::Stamp {
                path: path.clone(),
                stamp,
            });

            (path, saved)
        })
        .collect();
    reply.last(DiskMsg::Written(written));
}
