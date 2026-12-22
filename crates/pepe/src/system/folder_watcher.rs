//! Слежка за каталогами. Вместе с каждым слушается и его предок: по нему видно, что каталог
//! появился заново.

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

use super::{WakeFn, WatchEvent};
use crate::exec::work::{SubscriptionId, SubscriptionSender};

struct Watch {
    /// Каталог; сообщается только о том, что лежит прямо в нём.
    root: PathBuf,
    sender: SubscriptionSender<WatchEvent>,
}

#[derive(Default)]
struct WatcherState {
    /// `None` - слежка ещё не нужна или остановилась.
    watcher: Option<Watcher>,
    watches: BTreeMap<SubscriptionId, Watch>,
    /// Каталоги, которые сейчас слушает ядро.
    watched_dirs: BTreeSet<PathBuf>,
}

pub(super) struct FolderWatcher {
    state: Arc<Mutex<WatcherState>>,
    wake: WakeFn,
}

/// События от ядра: изменения и потеряна ли их часть. Ошибка - слежка остановилась.
type Batch = Result<(Vec<FileChange>, bool), String>;

/// Получила ли события хоть одна подписка.
#[derive(PartialEq)]
enum DispatchOutcome {
    Sent,
    NothingSent,
}

fn lock(state: &Mutex<WatcherState>) -> MutexGuard<'_, WatcherState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Что надо слушать, чтобы следить за каталогами `roots`: каждый из них и его ближайшего предка,
/// который есть.
fn dirs_to_watch(roots: &[PathBuf], is_dir: &impl Fn(&Path) -> bool) -> BTreeSet<PathBuf> {
    let mut dirs = BTreeSet::new();
    for root in roots.iter().filter(|root| root.is_absolute()) {
        let existing_ancestor = root.ancestors().skip(1).find(|dir| is_dir(dir));
        let existing_root = Some(&**root).filter(|dir| is_dir(dir));
        dirs.extend(
            [existing_root, existing_ancestor]
                .into_iter()
                .flatten()
                .map(Path::to_owned),
        );
    }

    dirs
}

/// Приводит список каталогов, которые слушает ядро, к нужному для `roots`. С `rewatch_all`
/// подписывается заново и на те, что уже слушает: по их путям могли появиться другие каталоги.
/// Каталог может появиться, пока идёт подписка на его предка, и событий о нём не будет. Поэтому
/// проверка повторяется, пока список не сойдётся.
fn update_watched_dirs(
    (watcher, watched_dirs): (&mut Watcher, &mut BTreeSet<PathBuf>),
    roots: &[PathBuf],
    mut rewatch_all: bool,
    is_dir: impl Fn(&Path) -> bool,
) {
    loop {
        let needed_dirs = dirs_to_watch(roots, &is_dir);
        if !rewatch_all && needed_dirs == *watched_dirs {
            return;
        }
        for dir in watched_dirs.iter() {
            if rewatch_all || !needed_dirs.contains(dir) {
                watcher.unwatch(dir);
            }
        }
        for dir in &needed_dirs {
            if rewatch_all || !watched_dirs.contains(dir) {
                watcher.watch(dir);
            }
        }
        (*watched_dirs, rewatch_all) = (needed_dirs, false);
    }
}

impl WatcherState {
    fn update_watched_dirs(&mut self, rewatch_all: bool) {
        let Some(watcher) = &mut self.watcher else {
            return;
        };
        let roots = self.watches.values().map(|watch| watch.root.clone());
        let roots: Vec<PathBuf> = roots.collect();
        update_watched_dirs(
            (watcher, &mut self.watched_dirs),
            &roots,
            rewatch_all,
            Path::is_dir,
        );
    }

    /// Рассылает события подпискам. Если сменился сам каталог подписки или его предок, что в нём
    /// изменилось, неизвестно: об этом сообщается одной из таких подписок.
    fn dispatch(&mut self, batch: Batch) -> DispatchOutcome {
        let (changes, has_lost_events) = match batch {
            Ok(events) => events,
            Err(_) => {
                *self = WatcherState {
                    watches: std::mem::take(&mut self.watches),
                    ..WatcherState::default()
                };
                (Vec::new(), true)
            }
        };
        let has_root_changed = |watch: &Watch| {
            let is_on_root_path = |change: &FileChange| {
                change.existence_changed && watch.root.starts_with(&change.path)
            };

            has_lost_events || changes.iter().any(is_on_root_path)
        };
        let needs_rewatch = self.watches.values().any(has_root_changed);
        if needs_rewatch {
            self.update_watched_dirs(true);
        }
        let mut outcome = DispatchOutcome::NothingSent;
        if let Some(watch) = self.watches.values().find(|watch| has_root_changed(watch)) {
            watch.sender.send(WatchEvent::EventsLost);
            outcome = DispatchOutcome::Sent;
        }
        for watch in self
            .watches
            .values()
            .filter(|watch| !has_root_changed(watch))
        {
            let is_temporary_file = |path: &Path| path.file_name().is_some_and(is_temporary);
            let is_inside = |change: &&FileChange| {
                change.path.parent() == Some(&*watch.root) && !is_temporary_file(&change.path)
            };
            let inside_changes: Vec<FileChange> =
                changes.iter().filter(is_inside).cloned().collect();
            if !inside_changes.is_empty() {
                watch.sender.send(WatchEvent::Paths(inside_changes));
                outcome = DispatchOutcome::Sent;
            }
        }

        outcome
    }
}

/// Принимает события от ядра. Ошибка значит, что системы уже нет.
fn receive(
    state: &Weak<Mutex<WatcherState>>,
    wake: &WakeFn,
    batch: Batch,
) -> Result<(), EventLoopClosed> {
    let state = state.upgrade().ok_or(EventLoopClosed)?;
    let outcome = lock(&state).dispatch(batch);
    if outcome == DispatchOutcome::Sent {
        wake();
    }

    Ok(())
}

impl FolderWatcher {
    pub(super) fn new(wake: WakeFn) -> Self {
        FolderWatcher {
            state: Arc::default(),
            wake,
        }
    }

    pub(super) fn watch(&self, root: PathBuf, sender: SubscriptionSender<WatchEvent>) {
        let mut state = lock(&self.state);
        if state.watcher.is_none() {
            let (weak_state, wake) = (Arc::downgrade(&self.state), self.wake.clone());
            let proxy = Proxy::new(move |batch| receive(&weak_state, &wake, batch));
            match Watcher::start(proxy) {
                Ok(watcher) => state.watcher = Some(watcher),
                Err(error) => log!("слежка за диском не запущена: {error}"),
            }
        }
        state.watches.insert(sender.id(), Watch { root, sender });
        state.update_watched_dirs(false);
    }

    #[cfg(test)]
    pub(super) fn report_lost_events(&self) {
        let batch = Ok((Vec::new(), true));
        assert!(receive(&Arc::downgrade(&self.state), &self.wake, batch).is_ok());
    }

    pub(super) fn stop(&self, id: SubscriptionId) {
        let mut state = lock(&self.state);
        if state.watches.remove(&id).is_some() {
            state.update_watched_dirs(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fs};

    use pepe_lib::infra::util::TempDir;

    use super::*;

    /// Каталог появляется между проверкой каталогов и подпиской на предка: событий о нём не будет.
    #[test]
    fn directory_made_while_its_parent_is_armed_is_heard() {
        let home = TempDir::new("watch-gap");
        let root = home.join("p");
        let mut watcher = Watcher::start(Proxy::new(|_| Ok(()))).unwrap();
        let (mut watched_dirs, is_created) =
            (BTreeSet::from([home.to_path_buf()]), Cell::new(false));
        let is_dir = |dir: &Path| {
            let exists = dir.is_dir();
            if dir == root && !is_created.replace(true) {
                fs::create_dir(&root).unwrap();
            }

            exists
        };
        update_watched_dirs(
            (&mut watcher, &mut watched_dirs),
            std::slice::from_ref(&root),
            true,
            is_dir,
        );
        assert_eq!(watched_dirs, BTreeSet::from([home.to_path_buf(), root]));
    }
}
