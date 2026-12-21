//! Слежка за каталогами через inotify: ядро сообщает о созданных, изменённых, удалённых
//! и переименованных файлах, поток пересылает их редактору пачками.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use inotify::{EventMask, Inotify, WatchDescriptor, WatchMask, Watches};

use crate::{infra::proxy::Proxy, platform::FileChange};

/// Сколько поток ждёт продолжения пачки событий: `git checkout` и запись через временный
/// файл дают их очередью, и редактор получает её одним событием.
const BATCH_WAIT: Duration = Duration::from_millis(50);

type WatchedDirs = Arc<Mutex<HashMap<WatchDescriptor, PathBuf>>>;

/// Переносит пути подписок внутри `old` в `new`.
fn retarget(watched: &mut HashMap<WatchDescriptor, PathBuf>, old: &Path, new: &Path) {
    for dir in watched.values_mut() {
        if let Some(moved) = crate::infra::util::path_after_move(dir, old, new) {
            *dir = moved;
        }
    }
}

/// Подписки на каталоги.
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
    /// Запускает поток слежки; изменения приходят пачками: пути, которых они коснулись,
    /// по одному на путь, и `true`, если очередь ядра переполнилась и часть событий потеряна.
    /// Остановка слежки приходит текстом ошибки.
    pub fn start(proxy: Proxy<Result<(Vec<FileChange>, bool), String>>) -> std::io::Result<Self> {
        let mut inotify = Inotify::init()?;
        let watched: WatchedDirs = Arc::default();
        let (watches, shared) = (inotify.watches(), watched.clone());
        crate::infra::panics::spawn("слежка за диском", move || {
            let mut buffer = [0; 16 * 1024];
            // Прежние пути переименований по cookie и номер пачки: пара `MOVED_FROM` и
            // `MOVED_TO` переносит подписки каталогов внутри переименованного. Пара может
            // разойтись по двум пачкам; непарный прежний путь живёт до конца следующей.
            let mut from = HashMap::<u32, (PathBuf, u64)>::new();
            for batch in 0u64.. {
                let (mut paths, mut lost) = (BTreeMap::<PathBuf, bool>::new(), false);
                let events = match inotify.read_events_blocking(&mut buffer) {
                    Ok(events) => events,
                    Err(error) => {
                        log!("слежка за диском остановлена: {error}");
                        let failed = format!(
                            "слежка за диском остановлена: {error}; изменения на диске видны \
                             при возврате в окно"
                        );
                        let _ = proxy.send_event(Err(failed));
                        return;
                    }
                };
                let mut take = |events: inotify::Events<'_>| {
                    let mut watched = shared.lock().unwrap_or_else(|poison| poison.into_inner());
                    for event in events {
                        lost |= event.mask.contains(EventMask::Q_OVERFLOW);
                        if event.mask.contains(EventMask::IGNORED) {
                            watched.remove(&event.wd);
                        } else if let Some(dir) = watched.get(&event.wd) {
                            let path = event
                                .name
                                .map_or_else(|| dir.clone(), |name| dir.join(name));
                            let presence = !(event.mask & !EventMask::CLOSE_WRITE).is_empty();
                            *paths.entry(path.clone()).or_default() |= presence;
                            if event.mask.contains(EventMask::MOVED_FROM) {
                                from.insert(event.cookie, (path, batch));
                            } else if event.mask.contains(EventMask::MOVED_TO)
                                && let Some((old, _)) = from.remove(&event.cookie)
                            {
                                retarget(&mut watched, &old, &path);
                            }
                        }
                    }
                };
                take(events);
                // Хвост пачки: всё, что пришло за время ожидания.
                thread::sleep(BATCH_WAIT);
                if let Ok(events) = inotify.read_events(&mut buffer) {
                    take(events);
                }
                from.retain(|_, (_, at)| *at == batch);
                let paths = (paths.into_iter())
                    .map(|(path, presence)| FileChange {
                        path,
                        existence_changed: presence,
                    })
                    .collect();
                // Ошибка отправки означает, что цикл событий уже завершён.
                if proxy.send_event(Ok((paths, lost))).is_err() {
                    return;
                }
            }
        });

        Ok(Self { watches, watched })
    }

    /// Подписывается на каталог `dir`. Повторная подписка на тот же каталог даёт ядру ту же
    /// подписку: её путь обновляется.
    pub fn watch(&mut self, dir: &Path) {
        let mut watched = (self.watched.lock()).unwrap_or_else(|poison| poison.into_inner());
        let mask = WatchMask::CREATE
            | WatchMask::DELETE
            | WatchMask::MOVED_FROM
            | WatchMask::MOVED_TO
            | WatchMask::CLOSE_WRITE
            | WatchMask::DELETE_SELF
            | WatchMask::MOVE_SELF
            | WatchMask::ONLYDIR;
        // Каталог, который пропал раньше подписки, уберёт из дерева проверка каталога над ним.
        if let Ok(wd) = self.watches.add(dir, mask) {
            watched.insert(wd, dir.to_owned());
        }
    }

    /// Снимает подписку на каталог `dir`.
    pub fn unwatch(&mut self, dir: &Path) {
        let mut watched = (self.watched.lock()).unwrap_or_else(|poison| poison.into_inner());
        let found = watched.iter().find(|(_, known)| *known == dir);
        if let Some(wd) = found.map(|(wd, _)| wd.clone()) {
            watched.remove(&wd);
            // Каталог мог пропасть: подписка снята ядром.
            let _ = self.watches.remove(wd);
        }
    }
}
