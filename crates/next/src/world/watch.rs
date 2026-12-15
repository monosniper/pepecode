//! Слежка за каталогами: каждый - вместе с предком, в котором он появится заново.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use pepe_lib::{
    files::disk::save::is_temporary,
    infra::proxy::{EventLoopClosed, Proxy},
    platform::{Change, Watcher},
};

use super::{Wake, Watched};
use crate::exec::work::{Feed, SubId};

struct Watch {
    root: PathBuf,
    feed: Feed<Watched>,
}

#[derive(Default)]
struct State {
    /// `None` - слежки нет: ещё не просили или она остановилась.
    watcher: Option<Watcher>,
    watches: BTreeMap<SubId, Watch>,
    /// Каталоги, на которые подписано ядро.
    armed: BTreeSet<PathBuf>,
}

pub(super) struct Watching {
    state: Arc<Mutex<State>>,
    wake: Wake,
}

/// Пачка от ядра: пути и потеряна ли часть событий; ошибка - слежка остановилась.
type Batch = Result<(Vec<Change>, bool), String>;

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Что слушать ради каталога `root`: его и ближайшего живого предка.
fn places(root: &Path) -> impl Iterator<Item = &Path> {
    let above = root.ancestors().skip(1).find(|dir| dir.is_dir());

    [root].into_iter().filter(|dir| dir.is_dir()).chain(above)
}

impl State {
    /// Подписки ядра - по нынешним каталогам; `again` - подписаться и на те, что уже слушали:
    /// по их путям могли встать другие каталоги.
    fn arm(&mut self, again: bool) {
        let Some(watcher) = &mut self.watcher else {
            return;
        };
        let roots = self.watches.values().map(|watch| &watch.root);
        let wanted: BTreeSet<PathBuf> = roots
            .filter(|root| root.is_absolute())
            .flat_map(|root| places(root))
            .map(Path::to_owned)
            .collect();
        for dir in &self.armed {
            if again || !wanted.contains(dir) {
                watcher.unwatch(dir);
            }
        }
        for dir in &wanted {
            if again || !self.armed.contains(dir) {
                watcher.watch(dir);
            }
        }
        self.armed = wanted;
    }

    /// Пачка `batch` - слушающим. Сменился сам каталог слежки или его предок - что в нём
    /// сменилось, не узнать. `true` - кому-то сказано.
    fn heard(&mut self, batch: Batch) -> bool {
        let (changes, lost) = match batch {
            Ok(heard) => heard,
            Err(_) => {
                *self = State {
                    watches: std::mem::take(&mut self.watches),
                    ..State::default()
                };
                (Vec::new(), true)
            }
        };
        let moved = |watch: &Watch| {
            let above = |change: &Change| change.presence && watch.root.starts_with(&change.path);

            lost || changes.iter().any(above)
        };
        let again = self.watches.values().any(moved);
        if again {
            self.arm(true);
        }
        let mut told = false;
        for watch in self.watches.values() {
            if moved(watch) {
                watch.feed.send(Watched::Lost);
                told = true;
                continue;
            }
            let temporary = |path: &Path| path.file_name().is_some_and(is_temporary);
            let inside = |path: &&PathBuf| path.starts_with(&watch.root) && !temporary(path);
            let paths = changes.iter().map(|change| &change.path).filter(inside);
            let paths: Vec<PathBuf> = paths.cloned().collect();
            if !paths.is_empty() {
                watch.feed.send(Watched::Paths(paths));
                told = true;
            }
        }

        told
    }
}

/// Принимает пачку; края нет - слушать некому.
fn receive(state: &Weak<Mutex<State>>, wake: &Wake, batch: Batch) -> Result<(), EventLoopClosed> {
    let state = state.upgrade().ok_or(EventLoopClosed)?;
    let told = lock(&state).heard(batch);
    if told {
        wake();
    }

    Ok(())
}

impl Watching {
    pub(super) fn new(wake: Wake) -> Self {
        Watching {
            state: Arc::default(),
            wake,
        }
    }

    pub(super) fn watch(&self, root: PathBuf, feed: Feed<Watched>) {
        let mut state = lock(&self.state);
        if state.watcher.is_none() {
            let (shared, wake) = (Arc::downgrade(&self.state), self.wake.clone());
            let proxy = Proxy::new(move |batch| receive(&shared, &wake, batch));
            match Watcher::start(proxy) {
                Ok(watcher) => state.watcher = Some(watcher),
                Err(error) => log!("слежка за диском не запущена: {error}"),
            }
        }
        state.watches.insert(feed.id(), Watch { root, feed });
        state.arm(false);
    }

    #[cfg(test)]
    pub(super) fn overflow(&self) {
        let batch = Ok((Vec::new(), true));
        assert!(receive(&Arc::downgrade(&self.state), &self.wake, batch).is_ok());
    }

    pub(super) fn stop(&self, id: SubId) {
        let mut state = lock(&self.state);
        if state.watches.remove(&id).is_some() {
            state.arm(false);
        }
    }
}
