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
use winit::event_loop::EventLoopProxy;

use crate::app::Event;

/// Сколько поток ждёт продолжения пачки событий: `git checkout` и запись через временный
/// файл дают их очередью, и редактор получает её одним событием.
const SETTLE: Duration = Duration::from_millis(50);

type Watched = Arc<Mutex<HashMap<WatchDescriptor, PathBuf>>>;

/// Путь, которого коснулось изменение.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: PathBuf,
    /// Путь появился, пропал или переименован, а не только переписан.
    pub presence: bool,
}

/// Подписки на каталоги.
pub struct Watcher {
    watches: Watches,
    watched: Watched,
}

impl Watcher {
    /// Запускает поток слежки; изменения приходят событием `Disk`: пути, которых они
    /// коснулись, по одному на путь, и `true`, если очередь ядра переполнилась и часть событий
    /// потеряна.
    pub fn start(proxy: EventLoopProxy<Event>) -> std::io::Result<Self> {
        let mut inotify = Inotify::init()?;
        let watched: Watched = Arc::default();
        let (watches, shared) = (inotify.watches(), watched.clone());
        thread::spawn(move || {
            let mut buffer = [0; 16 * 1024];
            loop {
                let (mut paths, mut lost) = (BTreeMap::<PathBuf, bool>::new(), false);
                let Ok(events) = inotify.read_events_blocking(&mut buffer) else {
                    return;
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
                            *paths.entry(path).or_default() |= presence;
                        }
                    }
                };
                take(events);
                // Хвост пачки: всё, что пришло за время ожидания.
                thread::sleep(SETTLE);
                if let Ok(events) = inotify.read_events(&mut buffer) {
                    take(events);
                }
                let paths = (paths.into_iter())
                    .map(|(path, presence)| Change { path, presence })
                    .collect();
                // Ошибка отправки означает, что цикл событий уже завершён.
                if proxy.send_event(Event::Disk(paths, lost)).is_err() {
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
        // Каталог, который пропал раньше подписки, уберёт из дерева сверка каталога над ним.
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

    /// Снимает все подписки: открыт другой проект.
    pub fn clear(&mut self) {
        let mut watched = (self.watched.lock()).unwrap_or_else(|poison| poison.into_inner());
        for (wd, _) in watched.drain() {
            // Каталог мог пропасть: подписка снята ядром.
            let _ = self.watches.remove(wd);
        }
    }
}
