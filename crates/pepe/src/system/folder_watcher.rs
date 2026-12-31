//! Слежка за каталогами. Вместе с каждым слушается и его предок: по нему видно, что каталог
//! появился заново. От предков выше нужно одно: не переименовали ли их самих - тогда у каталога уже
//! другой путь. О том, что лежит в них, ядро не сообщает, поэтому записи в домашнем каталоге никого
//! не будят.

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use pepe_core::visible_path;

use pepe_lib::{
    files::disk::save::is_temporary,
    infra::{
        failure::Failure,
        log,
        proxy::{EventLoopClosed, Proxy},
    },
    platform::{FileChange, WatchScope, Watcher},
};
use pepe_ui::text::UiText;

use super::{WakeFn, WatchEvent};
use crate::exec::work::{SubscriptionId, SubscriptionSender};

struct Watch {
    /// Каталог; сообщается только о том, что лежит прямо в нём.
    root: PathBuf,
    sender: SubscriptionSender<WatchEvent>,
}

/// Каталоги, которые слушает ядро, и о чём оно сообщает.
type WatchedDirs = BTreeMap<PathBuf, WatchScope>;

#[derive(Default)]
struct WatcherState {
    /// `None` - слежка ещё не нужна или остановилась.
    watcher: Option<Watcher>,
    watches: BTreeMap<SubscriptionId, Watch>,
    watched_dirs: WatchedDirs,
    /// Об отказе ядра уже сказано: следующие причины те же.
    is_refusal_reported: bool,
}

pub(super) struct FolderWatcher {
    state: Arc<Mutex<WatcherState>>,
    wake: WakeFn,
}

/// События от ядра: изменения и потеряна ли их часть. Ошибка - слежка остановилась.
type Batch = Result<(Vec<FileChange>, bool), Failure>;

/// Получила ли события хоть одна подписка.
#[derive(PartialEq)]
enum DispatchOutcome {
    Sent,
    NothingSent,
}

fn lock(state: &Mutex<WatcherState>) -> MutexGuard<'_, WatcherState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Что надо слушать, чтобы следить за каталогами `roots`: каждый из них, его ближайшего предка,
/// который есть, и переезд предков выше. Корень диска переехать не может.
fn dirs_to_watch(roots: &[PathBuf], is_dir: &impl Fn(&Path) -> bool) -> WatchedDirs {
    let mut dirs = WatchedDirs::new();
    for root in roots.iter().filter(|root| root.is_absolute()) {
        let existing_ancestor = root.ancestors().skip(1).find(|dir| is_dir(dir));
        let existing_root = Some(&**root).filter(|dir| is_dir(dir));
        let higher_ancestors = existing_ancestor.into_iter().flat_map(|dir| {
            let ancestors = dir.ancestors().skip(1);

            ancestors.filter(|dir| dir.parent().is_some())
        });
        for dir in higher_ancestors {
            dirs.entry(dir.to_owned()).or_insert(WatchScope::Location);
        }
        for dir in [existing_root, existing_ancestor].into_iter().flatten() {
            dirs.insert(dir.to_owned(), WatchScope::Contents);
        }
    }

    dirs
}

/// Приводит список каталогов, которые слушает ядро, к нужному для `roots`. С `rewatch_all`
/// подписывается заново и на те, что уже слушает: по их путям могли появиться другие каталоги.
/// Каталог может появиться, пока идёт подписка на его предка, и событий о нём не будет. Поэтому
/// проверка повторяется, пока список не сойдётся. Каталоги, на которые ядро не подписало, в список
/// не входят: следующий вызов попробует снова. Возвращает первый отказ ядра следить за тем, что лежит
/// в каталоге; без переезда предков слежка неполна, но сами файлы видны.
fn update_watched_dirs(
    (watcher, watched_dirs): (&mut Watcher, &mut WatchedDirs),
    roots: &[PathBuf],
    mut rewatch_all: bool,
    is_dir: impl Fn(&Path) -> bool,
) -> io::Result<()> {
    let mut result = Ok(());
    let mut refused_dirs = WatchedDirs::new();
    loop {
        let mut needed_dirs = dirs_to_watch(roots, &is_dir);
        needed_dirs.retain(|dir, _| !refused_dirs.contains_key(dir));
        if !rewatch_all && needed_dirs == *watched_dirs {
            return result;
        }
        for (dir, scope) in watched_dirs.iter() {
            if rewatch_all || needed_dirs.get(dir) != Some(scope) {
                watcher.unwatch(dir);
            }
        }
        for (dir, &scope) in &needed_dirs {
            if !rewatch_all && watched_dirs.get(dir) == Some(&scope) {
                continue;
            }
            if let Err(error) = watcher.watch(dir, scope) {
                if scope == WatchScope::Contents {
                    result = result.and(Err(error));
                }
                refused_dirs.insert(dir.clone(), scope);
            }
        }
        needed_dirs.retain(|dir, _| !refused_dirs.contains_key(dir));
        *watched_dirs = needed_dirs;
        rewatch_all = false;
    }
}

impl WatcherState {
    /// Подписывается на каталоги, нужные подпискам, и сообщает об отказе ядра.
    fn update_watched_dirs(
        &mut self,
        rewatch_all: bool,
        is_dir: impl Fn(&Path) -> bool,
    ) -> DispatchOutcome {
        let Some(watcher) = &mut self.watcher else {
            return DispatchOutcome::NothingSent;
        };
        let roots = self.watches.values().map(|watch| watch.root.clone());
        let roots: Vec<PathBuf> = roots.collect();
        let watched = (watcher, &mut self.watched_dirs);
        let Err(error) = update_watched_dirs(watched, &roots, rewatch_all, is_dir) else {
            return DispatchOutcome::NothingSent;
        };
        let error = Failure::new(UiText::NotWatched, error);

        self.report_refusal(error)
    }

    /// Сообщает одной из подписок, что изменения больше не видны, если об этом ещё не сказано.
    fn report_refusal(&mut self, error: Failure) -> DispatchOutcome {
        match self.watches.values().next() {
            Some(watch) if !std::mem::replace(&mut self.is_refusal_reported, true) => {
                watch.sender.send(WatchEvent::Refused(error));

                DispatchOutcome::Sent
            }
            _ => DispatchOutcome::NothingSent,
        }
    }

    /// Рассылает события подпискам. Если сменился сам каталог подписки или его предок, что в нём
    /// изменилось, неизвестно: об этом сообщается каждой такой подписке.
    fn dispatch(&mut self, batch: Batch) -> DispatchOutcome {
        let (changes, has_lost_events) = match batch {
            Ok(events) => events,
            Err(error) => {
                *self = WatcherState {
                    watches: std::mem::take(&mut self.watches),
                    ..WatcherState::default()
                };
                self.report_refusal(error);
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
        let mut outcome = match needs_rewatch {
            true => self.update_watched_dirs(true, Path::is_dir),
            false => DispatchOutcome::NothingSent,
        };
        for watch in self
            .watches
            .values()
            .filter(|watch| has_root_changed(watch))
        {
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

/// Пишет, что пришло от ядра, и убирает из `batch` сам журнал: запись о нём сменила бы его снова.
fn log_batch(batch: &mut Batch) {
    let Ok((changes, has_lost_events)) = batch else {
        return;
    };
    let count = changes.len();
    changes.retain(|change| !log::is_own_file(&change.path));
    if changes.is_empty() && (count > 0 || !*has_lost_events) {
        return;
    }
    let names = |existence_changed| {
        let changes = changes.iter();
        let changes = changes.filter(|change| change.existence_changed == existence_changed);
        let names: Vec<String> = changes
            .map(|it| visible_path(&it.path).into_text())
            .collect();

        names.join(", ")
    };
    debug_log!(
        "watch",
        "пришло: изменены [{}], появились или пропали [{}]{}",
        names(false),
        names(true),
        if *has_lost_events {
            ", часть событий потеряна"
        } else {
            ""
        }
    );
}

/// Принимает события от ядра. Ошибка значит, что системы уже нет.
fn receive(
    state: &Weak<Mutex<WatcherState>>,
    wake: &WakeFn,
    mut batch: Batch,
) -> Result<(), EventLoopClosed> {
    if log::is_debug() {
        log_batch(&mut batch);
    }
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
        let mut refusal = None;
        if state.watcher.is_none() {
            let (weak_state, wake) = (Arc::downgrade(&self.state), self.wake.clone());
            let proxy = Proxy::new(move |batch| receive(&weak_state, &wake, batch));
            match Watcher::start(proxy) {
                Ok(watcher) => state.watcher = Some(watcher),
                Err(error) => {
                    log!("слежка за диском не запущена: {error}");
                    refusal = Some(Failure::new(UiText::NotWatched, error));
                }
            }
        }
        state.watches.insert(sender.id(), Watch { root, sender });
        let outcome = match refusal {
            Some(error) => state.report_refusal(error),
            None => state.update_watched_dirs(false, Path::is_dir),
        };
        drop(state);
        if outcome == DispatchOutcome::Sent {
            (self.wake)();
        }
    }

    #[cfg(test)]
    pub(super) fn report_lost_events(&self) {
        let batch = Ok((Vec::new(), true));
        assert!(receive(&Arc::downgrade(&self.state), &self.wake, batch).is_ok());
    }

    pub(super) fn stop(&self, id: SubscriptionId) {
        let mut state = lock(&self.state);
        if state.watches.remove(&id).is_some() {
            // Подписки только снимаются: отказать ядру не в чем.
            state.update_watched_dirs(false, Path::is_dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fs, time::Duration};

    use pepe_lib::infra::util::TempDir;

    use super::*;

    fn contents(dir: &Path) -> (PathBuf, WatchScope) {
        (dir.to_owned(), WatchScope::Contents)
    }

    /// Каталоги, о содержимом которых сообщает ядро.
    fn contents_dirs(watched_dirs: &WatchedDirs) -> Vec<PathBuf> {
        let contents_dirs = watched_dirs
            .iter()
            .filter(|(_, scope)| **scope == WatchScope::Contents);

        contents_dirs.map(|(dir, _)| dir.clone()).collect()
    }

    /// Содержимое слушается у самого каталога и ближайшего предка, а у предков выше - только переезд.
    #[test]
    fn only_the_move_of_higher_ancestors_is_watched() {
        let roots = [PathBuf::from("/home/u/work/p"), "/home/u/work/p/src".into()];
        let location = |dir: &str| (PathBuf::from(dir), WatchScope::Location);
        let existing = |dir: &str| contents(Path::new(dir));
        let expected = [
            location("/home"),
            location("/home/u"),
            existing("/home/u/work"),
            existing("/home/u/work/p"),
            existing("/home/u/work/p/src"),
        ];
        assert_eq!(dirs_to_watch(&roots, &|_| true), expected.into());
        // Проекта нет: его появление видно в ближайшем каталоге, который есть.
        let is_dir = |dir: &Path| !dir.starts_with("/home/u/work");
        let expected = [location("/home"), existing("/home/u")];
        assert_eq!(dirs_to_watch(&roots, &is_dir), expected.into());
    }

    /// Переименован каталог далеко над корнем: подписчик об этом узнаёт, а когда каталог вернулся,
    /// снова видит его файлы.
    #[test]
    fn move_of_a_distant_ancestor_is_told_about() {
        let home = TempDir::new("watch-ancestor");
        let (ancestor, moved) = (home.join("a"), home.join("другое"));
        let root = ancestor.join("b/c/p");
        fs::create_dir_all(&root).unwrap();
        let (events_sender, events) = std::sync::mpsc::channel();
        let watcher = FolderWatcher::new(Arc::new(|| {}));
        let sender = SubscriptionSender::new(1, move |event| {
            let _ = events_sender.send(event);
        });
        watcher.watch(root.clone(), sender);
        let next = || {
            events
                .recv_timeout(Duration::from_secs(10))
                .expect("событие")
        };
        fs::write(ancestor.join("чужой"), "").unwrap();
        fs::rename(&ancestor, &moved).unwrap();
        assert!(matches!(next(), WatchEvent::EventsLost));
        fs::rename(&moved, &ancestor).unwrap();
        assert!(matches!(next(), WatchEvent::EventsLost));
        fs::write(root.join("свой"), "").unwrap();
        let expected = root.join("свой");
        let is_own_file = |event| match event {
            WatchEvent::Paths(changes) => changes.iter().any(|change| change.path == expected),
            _ => false,
        };
        while !is_own_file(next()) {}
    }

    /// Каталог появляется между проверкой каталогов и подпиской на предка: событий о нём не будет.
    #[test]
    fn directory_made_while_its_parent_is_armed_is_heard() {
        let home = TempDir::new("watch-gap");
        let root = home.join("p");
        let mut watcher = Watcher::start(Proxy::new(|_| Ok(()))).unwrap();
        let (mut watched_dirs, is_created) =
            (WatchedDirs::from([contents(&home)]), Cell::new(false));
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
        )
        .unwrap();
        assert_eq!(contents_dirs(&watched_dirs), [home.to_path_buf(), root]);
    }

    /// Об отказе ядра узнаёт одна подписка и один раз. Отказ вызывает имя длиннее предела файловой
    /// системы.
    #[test]
    fn refusal_of_the_kernel_is_told_once() {
        let home = TempDir::new("watch-refused");
        let received_events = Arc::new(Mutex::new(Vec::new()));
        let sender = |number| {
            let received_events = received_events.clone();

            SubscriptionSender::new(number, move |event| {
                received_events.lock().unwrap().push(event)
            })
        };
        let mut state = WatcherState {
            watcher: Some(Watcher::start(Proxy::new(|_| Ok(()))).unwrap()),
            ..WatcherState::default()
        };
        for number in [1, 2] {
            let (root, sender) = (home.join("n".repeat(300)), sender(number));
            state.watches.insert(sender.id(), Watch { root, sender });
        }
        let outcomes = [true, true].map(|all| state.update_watched_dirs(all, |_| true));
        assert!(outcomes == [DispatchOutcome::Sent, DispatchOutcome::NothingSent]);
        let received_events = received_events.lock().unwrap();
        assert!(
            matches!(&received_events[..], [WatchEvent::Refused(_)]),
            "{received_events:?}"
        );
    }

    /// Подписка на каталог `root`, которая складывает события в `received_events`.
    fn add_watch(
        state: &mut WatcherState,
        root: PathBuf,
        received_events: &Arc<Mutex<Vec<WatchEvent>>>,
    ) {
        let received_events = Arc::clone(received_events);
        let sender =
            SubscriptionSender::new(1, move |event| received_events.lock().unwrap().push(event));
        state.watches.insert(sender.id(), Watch { root, sender });
    }

    /// Поток ядра остановился: об этом сказано, и всё сверяется с диском.
    #[test]
    fn stopped_watcher_is_told_about() {
        let home = TempDir::new("watch-stopped");
        let received_events = Arc::default();
        let mut state = WatcherState {
            watcher: Some(Watcher::start(Proxy::new(|_| Ok(()))).unwrap()),
            is_refusal_reported: true,
            ..WatcherState::default()
        };
        add_watch(&mut state, home.to_path_buf(), &received_events);
        let failure = Failure::new(UiText::WatchStopped, "поток упал");
        assert!(state.dispatch(Err(failure.clone())) == DispatchOutcome::Sent);
        assert!(state.watcher.is_none());
        let received_events = received_events.lock().unwrap();
        let [WatchEvent::Refused(error), WatchEvent::EventsLost] = &received_events[..] else {
            panic!("{received_events:?}");
        };
        assert_eq!(error, &failure);
    }

    /// Каталог, за которым ядро следить отказалось, не считается слушаемым, и следующая перемена
    /// подписок просит о нём снова. Отказ вызывает имя длиннее предела файловой системы.
    #[test]
    fn refused_directory_is_tried_again() {
        let home = TempDir::new("watch-retry");
        let roots = [home.join("n".repeat(300))];
        let mut watcher = Watcher::start(Proxy::new(|_| Ok(()))).unwrap();
        let mut watched_dirs = WatchedDirs::new();
        for _ in 0..2 {
            let watched = (&mut watcher, &mut watched_dirs);
            assert!(update_watched_dirs(watched, &roots, false, |_| true).is_err());
            assert_eq!(contents_dirs(&watched_dirs), [home.to_path_buf()]);
        }
    }

    /// О потере событий узнаёт каждая затронутая подписка: у каждой свой подписчик.
    #[test]
    fn lost_events_are_told_to_everyone() {
        let home = TempDir::new("watch-lost");
        let received_events = Arc::new(Mutex::new(Vec::new()));
        let mut state = WatcherState {
            watcher: Some(Watcher::start(Proxy::new(|_| Ok(()))).unwrap()),
            ..WatcherState::default()
        };
        for number in [1, 2] {
            let received_events = received_events.clone();
            let sender = SubscriptionSender::new(number, move |event| {
                received_events.lock().unwrap().push((number, event))
            });
            let root = home.to_path_buf();
            state.watches.insert(sender.id(), Watch { root, sender });
        }
        state.dispatch(Ok((Vec::new(), true)));
        let received_events = received_events.lock().unwrap();
        assert!(
            matches!(
                &received_events[..],
                [(1, WatchEvent::EventsLost), (2, WatchEvent::EventsLost)]
            ),
            "{received_events:?}"
        );
    }
}
