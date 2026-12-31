//! Слежка за каталогами через inotify: ядро сообщает о созданных, изменённых, удалённых и
//! переименованных файлах, а отдельный поток пересылает эти события редактору пачками.

use std::{
    collections::{BTreeMap, HashMap},
    io::{
        self,
        ErrorKind::{AlreadyExists, NotADirectory, NotFound, PermissionDenied},
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use inotify::{EventMask, Inotify, WatchDescriptor, WatchMask, Watches};

use crate::{
    infra::{failure::Failure, proxy::Proxy},
    platform::{FileChange, WatchScope},
    text::UiText,
};

/// Сколько поток ждёт продолжения пачки событий. `git checkout` и запись через временный файл дают
/// сразу много событий, и редактор получает их одним сообщением.
const BATCH_WAIT: Duration = Duration::from_millis(50);

/// Каталоги, за которыми следят, и что о каждом важно. Номер подписки у каталога один, а путей
/// бывает несколько: к нему ведут и символьные ссылки.
type DirsByWatch = HashMap<WatchDescriptor, Vec<(PathBuf, WatchScope)>>;
type WatchedDirs = Arc<Mutex<DirsByWatch>>;

/// Заменяет `old` на `new` в путях подписок, которые лежат внутри переименованного каталога.
fn retarget(watched: &mut DirsByWatch, old: &Path, new: &Path) {
    for (dir, _) in watched.values_mut().flatten() {
        if let Some(new_dir) = crate::infra::util::path_after_move(dir, old, new) {
            *dir = new_dir;
        }
    }
}

pub struct Watcher {
    watches: Watches,
    watched: WatchedDirs,
}

impl std::fmt::Debug for Watcher {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Watcher")
    }
}

impl Watcher {
    /// Запускает поток слежки, который присылает изменения пачками. В пачке каждый путь встречается
    /// один раз, а `true` означает, что очередь ядра переполнилась и часть событий потеряна. Если
    /// слежка остановилась, приходит неудача.
    pub fn start(proxy: Proxy<Result<(Vec<FileChange>, bool), Failure>>) -> std::io::Result<Self> {
        let mut inotify = Inotify::init()?;
        let watched: WatchedDirs = Arc::default();
        let (watches, thread_watched) = (inotify.watches(), watched.clone());
        crate::infra::panics::spawn("слежка за диском", move || {
            let mut buffer = [0; 16 * 1024];
            // Прежние пути переименований по cookie и номер пачки, в которой они пришли. По паре
            // `MOVED_FROM` и `MOVED_TO` переносятся подписки каталогов внутри переименованного.
            // Половины пары могут прийти в соседних пачках, поэтому путь без пары хранится до конца
            // следующей.
            let mut old_paths = HashMap::<u32, (Vec<PathBuf>, u64)>::new();
            for batch in 0u64.. {
                let (mut paths, mut is_overflowed) = (BTreeMap::<PathBuf, bool>::new(), false);
                let events = match inotify.read_events_blocking(&mut buffer) {
                    Ok(events) => events,
                    Err(error) => {
                        log!("слежка за диском остановлена: {error}");
                        let failure = Failure::new(UiText::WatchStopped, error);
                        let _ = proxy.send_event(Err(failure));
                        return;
                    }
                };
                let mut collect_events = |events: inotify::Events<'_>| {
                    let mut watched = thread_watched
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    for event in events {
                        is_overflowed |= event.mask.contains(EventMask::Q_OVERFLOW);
                        if event.mask.contains(EventMask::IGNORED) {
                            watched.remove(&event.wd);
                        } else if let Some(dirs) = watched.get(&event.wd) {
                            // Имя есть у события о том, что лежит в каталоге.
                            let told_dirs = dirs.iter().filter(|(_, scope)| {
                                event.name.is_none() || *scope == WatchScope::Contents
                            });
                            let told_paths: Vec<PathBuf> = told_dirs
                                .map(|(dir, _)| event.name.map_or(dir.clone(), |it| dir.join(it)))
                                .collect();
                            let existence_changed =
                                !(event.mask & !EventMask::CLOSE_WRITE).is_empty();
                            for path in &told_paths {
                                *paths.entry(path.clone()).or_default() |= existence_changed;
                            }
                            if event.mask.contains(EventMask::MOVED_FROM) {
                                old_paths.insert(event.cookie, (told_paths, batch));
                            } else if event.mask.contains(EventMask::MOVED_TO)
                                && let Some((old_paths, _)) = old_paths.remove(&event.cookie)
                            {
                                // Внутри одного каталога пути стоят в одном порядке.
                                for (index, old) in old_paths.iter().enumerate() {
                                    let new = told_paths.get(index).or(told_paths.first());
                                    if let Some(new) = new {
                                        retarget(&mut watched, old, new);
                                    }
                                }
                            }
                        }
                    }
                };
                collect_events(events);
                // Добавляет в пачку всё, что пришло за время ожидания.
                thread::sleep(BATCH_WAIT);
                if let Ok(events) = inotify.read_events(&mut buffer) {
                    collect_events(events);
                }
                old_paths.retain(|_, (_, old_batch)| *old_batch == batch);
                let paths = (paths.into_iter())
                    .map(|(path, existence_changed)| FileChange {
                        path,
                        existence_changed,
                    })
                    .collect();
                // Ошибка отправки означает, что цикл событий уже завершён.
                if proxy.send_event(Ok((paths, is_overflowed))).is_err() {
                    return;
                }
            }
        });

        Ok(Self { watches, watched })
    }

    /// Подписывается на каталог `dir`. Если за ним уже следят по другому пути, ядро отвечает прежним
    /// номером, и события приходят по обоим. Подписка `WatchScope::Location` прежнюю не заменяет: по
    /// другому пути за тем же каталогом могут следить целиком; если каталог закрыт для чтения, её
    /// нет. Ошибка - ядро отказало: например, кончился предел подписок
    /// `fs.inotify.max_user_watches`.
    pub fn watch(&mut self, dir: &Path, scope: WatchScope) -> io::Result<()> {
        let mut watched = (self.watched.lock()).unwrap_or_else(|poison| poison.into_inner());
        let mask = match scope {
            WatchScope::Location => WatchMask::MOVE_SELF | WatchMask::MASK_CREATE,
            WatchScope::Contents => {
                WatchMask::CREATE
                    | WatchMask::DELETE
                    | WatchMask::MOVED_FROM
                    | WatchMask::MOVED_TO
                    | WatchMask::CLOSE_WRITE
                    | WatchMask::DELETE_SELF
                    | WatchMask::MOVE_SELF
            }
        };
        match self.watches.add(dir, mask | WatchMask::ONLYDIR) {
            Ok(descriptor) => {
                let dirs = watched.entry(descriptor).or_default();
                dirs.retain(|(path, _)| path != dir);
                dirs.push((dir.to_owned(), scope));
            }
            // Каталог успел пропасть: из дерева его уберёт проверка каталога над ним.
            Err(error) if matches!(error.kind(), NotFound | NotADirectory) => {}
            Err(error)
                if scope == WatchScope::Location
                    && matches!(error.kind(), AlreadyExists | PermissionDenied) => {}
            Err(error) => {
                log!("слежка за {}: {error}", dir.display());

                return Err(error);
            }
        }

        Ok(())
    }

    /// Снимает подписку на каталог `dir`. У ядра она остаётся, пока за каталогом следят по другому
    /// пути.
    pub fn unwatch(&mut self, dir: &Path) {
        let mut watched = (self.watched.lock()).unwrap_or_else(|poison| poison.into_inner());
        let subscription =
            (watched.iter_mut()).find(|(_, dirs)| dirs.iter().any(|(path, _)| path == dir));
        let Some((descriptor, dirs)) = subscription else {
            return;
        };
        dirs.retain(|(path, _)| path != dir);
        if dirs.is_empty() {
            let descriptor = descriptor.clone();
            watched.remove(&descriptor);
            // Если каталог пропал, ядро уже сняло подписку само.
            let _ = self.watches.remove(descriptor);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::infra::{
        log,
        util::{TempDir, is_rerun},
    };

    /// Пропавший каталог - не отказ, а прочие ошибки ядра возвращаются и видны в журнале. Отказ
    /// вызывает имя длиннее предела файловой системы.
    #[test]
    fn refused_directory_is_an_error_in_the_log() {
        if !is_rerun(
            "",
            "platform::linux::watch::tests::refused_directory_is_an_error_in_the_log",
        ) {
            return;
        }
        let home = TempDir::new("watch-refused");
        log::start(Some(home.to_path_buf()));
        let mut watcher = Watcher::start(Proxy::new(|_| Ok(()))).unwrap();
        assert!(watcher.watch(&home, WatchScope::Contents).is_ok());
        let missing_dir = home.join("нет");
        assert!(watcher.watch(&missing_dir, WatchScope::Contents).is_ok());
        let refused_dir = home.join("n".repeat(300));
        let error = (watcher.watch(&refused_dir, WatchScope::Contents)).unwrap_err();
        log::flush();
        let text = fs::read_to_string(home.join("pepe.log")).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        let line = format!("слежка за {}: {error}", refused_dir.display());
        assert!(text.trim_end().ends_with(&line), "{text}");
    }

    /// За каталогом следят и по пути через ссылку: событие приходит по обоим, а отписка от одного
    /// второго не отменяет.
    #[test]
    fn directory_watched_by_two_paths_tells_by_both() {
        let home = TempDir::new("watch-aliases");
        let (dir, link) = (home.join("dir"), home.join("link"));
        fs::create_dir_all(dir.join("inner")).unwrap();
        crate::platform::symlink(&dir, &link).unwrap();
        let (sender, batches) = std::sync::mpsc::channel();
        let mut watcher = Watcher::start(Proxy::new(move |batch| {
            let _ = sender.send(batch);

            Ok(())
        }))
        .unwrap();
        for path in [&dir, &link, &dir.join("inner"), &link.join("inner")] {
            watcher.watch(path, WatchScope::Contents).unwrap();
        }
        let told_paths = || {
            let batch = batches.recv_timeout(Duration::from_secs(10)).unwrap();

            (batch.unwrap().0.into_iter())
                .map(|change| change.path)
                .collect::<Vec<_>>()
        };
        fs::write(dir.join("a"), "a").unwrap();
        assert_eq!(told_paths(), [dir.join("a"), link.join("a")]);
        // Подкаталог переименован: подписки на него едут по каждому пути.
        fs::rename(dir.join("inner"), dir.join("moved")).unwrap();
        told_paths();
        fs::write(dir.join("moved/b"), "b").unwrap();
        assert_eq!(told_paths(), [dir.join("moved/b"), link.join("moved/b")]);
        watcher.unwatch(&link);
        fs::write(dir.join("c"), "c").unwrap();
        assert_eq!(told_paths(), [dir.join("c")]);
    }

    /// Каталог, у которого важен только переезд, молчит о записи и новых файлах внутри, а о своём
    /// переименовании сообщает. Слежку за всем, что в нём лежит, такая подписка не отменяет.
    #[test]
    fn location_watch_tells_only_about_the_move() {
        let home = TempDir::new("watch-location");
        let (dir, link) = (home.join("dir"), home.join("link"));
        fs::create_dir(&dir).unwrap();
        crate::platform::symlink(&dir, &link).unwrap();
        let (sender, batches) = std::sync::mpsc::channel();
        let mut watcher = Watcher::start(Proxy::new(move |batch| {
            let _ = sender.send(batch);

            Ok(())
        }))
        .unwrap();
        watcher.watch(&dir, WatchScope::Location).unwrap();
        fs::write(dir.join("a"), "a").unwrap();
        fs::remove_file(dir.join("a")).unwrap();
        fs::rename(&dir, home.join("moved")).unwrap();
        let batch = batches.recv_timeout(Duration::from_secs(10)).unwrap();
        let moved = FileChange {
            path: dir.clone(),
            existence_changed: true,
        };
        assert_eq!(batch.unwrap(), (vec![moved], false));

        fs::rename(home.join("moved"), &dir).unwrap();
        watcher.unwatch(&dir);
        watcher.watch(&dir, WatchScope::Contents).unwrap();
        watcher.watch(&link, WatchScope::Location).unwrap();
        fs::write(dir.join("b"), "b").unwrap();
        let written = dir.join("b");
        let is_written = |batch: Result<(Vec<FileChange>, bool), Failure>| {
            (batch.unwrap().0.iter()).any(|change| change.path == written)
        };
        let wait = || batches.recv_timeout(Duration::from_secs(10)).unwrap();
        while !is_written(wait()) {}
    }
}
