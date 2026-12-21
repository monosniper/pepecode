//! Слежка за каталогами: каждый - вместе с предком, в котором он появится заново.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use pepe_lib::{
    files::disk::save::is_temporary,
    infra::proxy::{EventLoopClosed, Proxy},
    platform::{FileChange, Watcher},
};

use super::{Wake, Watched};
use crate::exec::work::{SubscriptionId, SubscriptionSender};

struct Watch {
    /// Каталог: слышно о том, что лежит прямо в нём.
    root: PathBuf,
    feed: SubscriptionSender<Watched>,
}

#[derive(Default)]
struct State {
    /// `None` - слежки нет: ещё не просили или она остановилась.
    watcher: Option<Watcher>,
    watches: BTreeMap<SubscriptionId, Watch>,
    /// Каталоги, на которые подписано ядро.
    armed: BTreeSet<PathBuf>,
}

pub(super) struct Watching {
    state: Arc<Mutex<State>>,
    wake: Wake,
}

/// Пачка от ядра: пути и потеряна ли часть событий; ошибка - слежка остановилась.
type Batch = Result<(Vec<FileChange>, bool), String>;

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Что слушать ради каталогов `roots`: каждый и его ближайшего живого предка.
fn places(roots: &[PathBuf], is_dir: &impl Fn(&Path) -> bool) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    for root in roots.iter().filter(|root| root.is_absolute()) {
        let above = root.ancestors().skip(1).find(|dir| is_dir(dir));
        let own = Some(&**root).filter(|dir| is_dir(dir));
        found.extend([own, above].into_iter().flatten().map(Path::to_owned));
    }

    found
}

/// Подписки ядра - по нынешним каталогам; `again` - подписаться и на те, что уже слушали: по их
/// путям могли встать другие каталоги. Каталог, который появился, пока подписывались на его
/// предка, ядро не назовёт: сверка - до тех пор, пока слушается всё нынешнее.
fn arm(
    (watcher, armed): (&mut Watcher, &mut BTreeSet<PathBuf>),
    roots: &[PathBuf],
    mut again: bool,
    is_dir: impl Fn(&Path) -> bool,
) {
    loop {
        let wanted = places(roots, &is_dir);
        if !again && wanted == *armed {
            return;
        }
        for dir in armed.iter() {
            if again || !wanted.contains(dir) {
                watcher.unwatch(dir);
            }
        }
        for dir in &wanted {
            if again || !armed.contains(dir) {
                watcher.watch(dir);
            }
        }
        (*armed, again) = (wanted, false);
    }
}

impl State {
    fn arm(&mut self, again: bool) {
        let Some(watcher) = &mut self.watcher else {
            return;
        };
        let roots = self.watches.values().map(|watch| watch.root.clone());
        let roots: Vec<PathBuf> = roots.collect();
        arm((watcher, &mut self.armed), &roots, again, Path::is_dir);
    }

    /// Пачка `batch` - слушающим. Сменился сам каталог слежки или его предок - что в нём
    /// сменилось, не узнать: об этом говорится одной из слежек. `true` - кому-то сказано.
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
            let above =
                |change: &FileChange| change.presence && watch.root.starts_with(&change.path);

            lost || changes.iter().any(above)
        };
        let again = self.watches.values().any(moved);
        if again {
            self.arm(true);
        }
        let mut told = false;
        if let Some(watch) = self.watches.values().find(|watch| moved(watch)) {
            watch.feed.send(Watched::Lost);
            told = true;
        }
        for watch in self.watches.values().filter(|watch| !moved(watch)) {
            let temporary = |path: &Path| path.file_name().is_some_and(is_temporary);
            let inside = |change: &&FileChange| {
                change.path.parent() == Some(&*watch.root) && !temporary(&change.path)
            };
            let inside: Vec<FileChange> = changes.iter().filter(inside).cloned().collect();
            if !inside.is_empty() {
                watch.feed.send(Watched::Paths(inside));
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

    pub(super) fn watch(&self, root: PathBuf, feed: SubscriptionSender<Watched>) {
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

    pub(super) fn stop(&self, id: SubscriptionId) {
        let mut state = lock(&self.state);
        if state.watches.remove(&id).is_some() {
            state.arm(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fs};

    use pepe_lib::infra::util::TempDir;

    use super::*;

    /// Каталог появился между сверкой каталогов и подпиской на предка: событий о нём не будет.
    #[test]
    fn directory_made_while_its_parent_is_armed_is_heard() {
        let home = TempDir::new("watch-gap");
        let root = home.join("p");
        let mut watcher = Watcher::start(Proxy::new(|_| Ok(()))).unwrap();
        let (mut armed, made) = (BTreeSet::from([home.to_path_buf()]), Cell::new(false));
        let is_dir = |dir: &Path| {
            let is = dir.is_dir();
            if dir == root && !made.replace(true) {
                fs::create_dir(&root).unwrap();
            }

            is
        };
        arm(
            (&mut watcher, &mut armed),
            std::slice::from_ref(&root),
            true,
            is_dir,
        );
        assert_eq!(armed, BTreeSet::from([home.to_path_buf(), root]));
    }
}
