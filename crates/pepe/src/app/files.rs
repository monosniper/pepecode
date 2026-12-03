//! Файлы проекта на диске: сверка дерева и открытых файлов с диском, создание,
//! переименование и удаление из панели файлов.

use std::{
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
    process::Command as Process,
    thread,
};

use pepe_core::{Buffer, Command, Editor};

use super::{App, Ask, Event, Prompt, Stamp, project::after_close};
use crate::settings;

/// Что сделано с файлом или каталогом на диске.
pub enum Filed {
    /// Создан файл или каталог (`true`).
    Made(PathBuf, bool),
    /// Переименован: прежний и новый путь.
    Moved(PathBuf, PathBuf),
    /// Убран в корзину.
    Gone(PathBuf),
}

impl App {
    /// Окно получило фокус: каталоги дерева и открытые файлы сверяются с диском. Так в редактор
    /// попадает сделанное вне его: в терминале, другой программой, агентом.
    pub(super) fn sync(&mut self) {
        if self.has_project() {
            let open = self.tree.nodes().iter().filter(|node| node.open);
            let dirs: Vec<_> = open.map(|node| node.path.clone()).collect();
            self.list(self.tree.root().to_owned(), true);
            dirs.into_iter().for_each(|dir| self.list(dir, true));
        }
        (0..self.tabs.len()).for_each(|index| self.recheck(index));
        self.heads();
    }

    /// Раз в `POLL`: раскрытые каталоги дерева сверяются с диском в фоновом потоке, и дерево
    /// перечитывает только изменившиеся; вкладки сверяются с файлами на диске. Пока идёт
    /// прошлая сверка, новая не начинается.
    pub(super) fn poll(&mut self) {
        if self.polling || !self.has_project() {
            return;
        }
        self.polling = true;
        let nodes = self.tree.nodes();
        let children = |at: usize, depth: usize| -> Vec<(std::ffi::OsString, bool)> {
            let under = nodes[at..].iter().take_while(|node| node.depth >= depth);
            let own = under.filter(|node| node.depth == depth);

            own.filter_map(|node| Some((node.path.file_name()?.to_owned(), node.dir)))
                .collect()
        };
        let mut known = vec![(self.tree.root().to_owned(), children(0, 0))];
        for (at, node) in nodes.iter().enumerate().filter(|(_, node)| node.open) {
            known.push((node.path.clone(), children(at + 1, node.depth + 1)));
        }
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            for (dir, mut was) in known {
                // Пропавший каталог уберёт сверка каталога над ним.
                let Ok(entries) = super::project::read(&dir) else {
                    continue;
                };
                let mut now: Vec<_> = (entries.iter())
                    .map(|entry| (entry.name.clone(), entry.dir))
                    .collect();
                now.sort();
                was.sort();
                if now != was {
                    // Ошибка отправки означает, что цикл событий уже завершён.
                    let _ = proxy.send_event(Event::Listed(dir, Ok(entries)));
                }
            }
            let _ = proxy.send_event(Event::Polled);
        });
        (0..self.tabs.len()).for_each(|index| self.recheck(index));
    }

    /// Перечитывает файл вкладки `index` с диска в фоновом потоке, если на диске у него
    /// сменились время правки или размер. Файл с несохранёнными правками не перечитывается:
    /// правки важнее.
    fn recheck(&self, index: usize) {
        let editor = &self.tabs[index];
        // Стенограмму работающего чата ведёт сам чат: её вкладка полнее файла на диске.
        let chatting = self.chats.contains_key(editor.buffer().path());
        if editor.is_dirty() || !editor.buffer().is_supported() || chatting {
            return;
        }
        let path = editor.buffer().path().to_owned();
        let (known, state, proxy) = (
            self.stamps.get(&path).copied(),
            editor.state(),
            self.proxy.clone(),
        );
        thread::spawn(move || {
            let now = stamp(&path);
            // Файл, который пропал или не читается, остаётся в редакторе как был.
            let changed = now.is_some() && now != known;
            if let Some(buffer) = changed.then(|| Buffer::open(&path).ok()).flatten() {
                // Ошибка отправки означает, что цикл событий уже завершён.
                let _ = proxy.send_event(Event::Reloaded(buffer, state, now));
            }
        });
    }

    /// Файл изменился на диске: вкладка получает новый текст, если с момента сверки её текст
    /// не правили и несохранённых правок в ней нет.
    pub(super) fn reloaded(&mut self, buffer: Buffer, state: u64, stamp: Option<Stamp>) {
        let Some(index) = self.tab_of(buffer.path()) else {
            return;
        };
        let editor = &self.tabs[index];
        if editor.state() != state || editor.is_dirty() || !buffer.is_supported() {
            return;
        }
        log!("перечитан с диска {}", buffer.path().display());
        // Отметка диска меняется вместе с текстом: вкладка, не принявшая новый текст, при
        // сохранении предупредит, что файл изменён.
        match stamp {
            Some(stamp) => self.stamps.insert(buffer.path().to_owned(), stamp),
            None => self.stamps.remove(buffer.path()),
        };
        self.tabs[index].apply(Command::Reload(buffer));
        self.highlight(index);
        self.blame(index);
        if settings::path().as_deref() == Some(self.tabs[index].buffer().path()) {
            self.configure(index);
        }
        if index == self.active {
            // Вхождения поиска относились к прежнему тексту.
            if self
                .prompt
                .as_ref()
                .is_some_and(|prompt| prompt.ask == Ask::Find)
            {
                self.dismiss();
            }
            self.painter.forget();
            self.redraw();
        }
    }

    /// Каталог, в котором создаётся новое: выбранный в дереве каталог, каталог выбранного файла
    /// либо корень проекта.
    fn base(&self) -> PathBuf {
        let node = self
            .tree
            .selected()
            .and_then(|row| self.tree.nodes().get(row));
        match node {
            Some(node) if node.dir => node.path.clone(),
            Some(node) => node.path.parent().unwrap_or(self.tree.root()).to_owned(),
            None => self.tree.root().to_owned(),
        }
    }

    /// Insert в панели файлов: строка ввода имени нового файла или каталога.
    pub(super) fn ask_create(&mut self) {
        self.doomed = None;
        self.target = self.base();
        self.prompt = Some(Prompt {
            ask: Ask::Create,
            text: String::new(),
        });
        self.redraw();
    }

    /// F2 в панели файлов: строка ввода нового имени выбранной строки.
    pub(super) fn ask_rename(&mut self) {
        let node = self
            .tree
            .selected()
            .and_then(|row| self.tree.nodes().get(row));
        self.doomed = None;
        if let Some(node) = node {
            self.target = node.path.clone();
            self.prompt = Some(Prompt {
                ask: Ask::Rename,
                text: node.name().into_owned(),
            });
            self.redraw();
        }
    }

    /// Создаёт файл или каталог с именем из строки ввода: имя с косой чертой в конце - каталог.
    pub(super) fn create(&mut self) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        let Some(name) = name(&prompt.text, true) else {
            return self.say(format!("имя \"{}\" не годится", prompt.text));
        };
        let (path, dir) = (self.target.join(name), prompt.text.ends_with('/'));
        self.file(move || {
            let made = if dir {
                fs::create_dir_all(&path)
            } else {
                (path.parent().map_or(Ok(()), fs::create_dir_all))
                    .and_then(|()| OpenOptions::new().write(true).create_new(true).open(&path))
                    .map(|_| ())
            };

            made.map(|()| Filed::Made(path.clone(), dir))
                .map_err(|error| failure(&path, error))
        });
    }

    /// Переименовывает выбранное в имя из строки ввода. Занятое имя проверяется перед
    /// переименованием и не затирается.
    pub(super) fn rename(&mut self) {
        let Some(prompt) = self.prompt.take() else {
            return;
        };
        let Some(name) = name(&prompt.text, false) else {
            return self.say(format!("имя \"{}\" не годится", prompt.text));
        };
        let old = self.target.clone();
        let new = old.with_file_name(name);
        if new == old {
            return self.redraw();
        }
        self.file(move || {
            let moved = match new.symlink_metadata() {
                Ok(_) => Err(io::Error::from(io::ErrorKind::AlreadyExists)),
                Err(_) => fs::rename(&old, &new),
            };

            moved
                .map(|()| Filed::Moved(old.clone(), new.clone()))
                .map_err(|error| failure(&new, error))
        });
    }

    /// Delete в панели файлов: первое нажатие спрашивает, второе убирает выбранное в корзину.
    /// Файл с несохранёнными правками не удаляется.
    pub(super) fn trash(&mut self) {
        let node = self
            .tree
            .selected()
            .and_then(|row| self.tree.nodes().get(row));
        let Some((path, name)) = node.map(|node| (node.path.clone(), node.name().into_owned()))
        else {
            return;
        };
        let dirty = self
            .tabs
            .iter()
            .any(|editor| editor.is_dirty() && editor.buffer().path().starts_with(&path));
        if dirty {
            return self.say(format!(
                "в \"{name}\" несохранённые правки: сначала сохраните или закройте вкладку"
            ));
        }
        if self.doomed.as_ref() != Some(&path) {
            self.say(format!(
                "убрать \"{name}\" в корзину? Delete ещё раз - убрать"
            ));
            self.doomed = Some(path);
            return;
        }
        self.doomed = None;
        self.file(move || {
            let trashed = Process::new("gio")
                .arg("trash")
                .arg("--")
                .arg(&path)
                .output();
            match trashed {
                Ok(output) if output.status.success() => Ok(Filed::Gone(path.clone())),
                Ok(output) => {
                    let reason = String::from_utf8_lossy(&output.stderr);

                    Err(format!("корзина: {}: {}", path.display(), reason.trim()))
                }
                Err(error) => Err(format!("корзина: не удалось запустить gio: {error}")),
            }
        });
    }

    /// Выполняет работу с диском в фоновом потоке; итог приходит событием `Filed`.
    fn file(&mut self, work: impl FnOnce() -> Result<Filed, String> + Send + 'static) {
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            // Ошибка отправки означает, что цикл событий уже завершён.
            let _ = proxy.send_event(Event::Filed(work()));
        });
        self.redraw();
    }

    /// Читает заново каталоги дерева, в которых лежит `path`: после создания, переименования
    /// или удаления.
    fn relist(&mut self, path: &Path) {
        let root = self.tree.root().to_owned();
        let above = path
            .ancestors()
            .skip(1)
            .take_while(|dir| dir.starts_with(&root));
        let above: Vec<_> = above.map(Path::to_owned).collect();
        above.into_iter().for_each(|dir| self.list(dir, true));
    }

    /// Работа с диском завершена: дерево и вкладки приводятся к новому состоянию диска.
    pub(super) fn filed(&mut self, filed: Filed) {
        match filed {
            Filed::Made(path, dir) => {
                log!("создан {}", path.display());
                self.relist(&path);
                self.tree.choose(path.clone());
                if !dir {
                    self.open_file(path);
                }
            }
            Filed::Moved(old, new) => {
                log!("переименован {} в {}", old.display(), new.display());
                for index in 0..self.tabs.len() {
                    let path = self.tabs[index].buffer().path().to_owned();
                    let Ok(rest) = path.strip_prefix(&old) else {
                        continue;
                    };
                    // Путь самого файла совпадает с прежним целиком: остатка нет.
                    let moved = if rest.as_os_str().is_empty() {
                        new.clone()
                    } else {
                        new.join(rest)
                    };
                    // Всё, что помнилось по прежнему пути, переезжает на новый.
                    self.colors.remove(&path);
                    self.blames.remove(&path);
                    self.changes.remove(&path);
                    self.shut(&path);
                    if let Some(picture) = self.pictures.remove(&path) {
                        self.pictures.insert(moved.clone(), picture);
                    }
                    if let Some(stamp) = self.stamps.remove(&path) {
                        self.stamps.insert(moved.clone(), stamp);
                    }
                    self.tabs[index].apply(Command::Retarget(moved));
                    self.highlight(index);
                    self.blame(index);
                    self.diff(index);
                }
                self.relist(&old);
                self.tree.choose(new);
            }
            Filed::Gone(path) => {
                log!("убран в корзину {}", path.display());
                // Вкладка, в которой за время удаления появились правки, остаётся: её текст
                // больше нигде не лежит.
                let gone = |editor: &Editor| {
                    !editor.is_dirty() && editor.buffer().path().starts_with(&path)
                };
                let doomed: Vec<_> = (0..self.tabs.len())
                    .rev()
                    .filter(|&index| gone(&self.tabs[index]))
                    .collect();
                for &index in &doomed {
                    self.forget(index);
                    self.active = after_close(self.active, index, self.tabs.len());
                }
                if !doomed.is_empty() {
                    self.settle();
                }
                self.relist(&path);
            }
        }
        self.redraw();
    }
}

/// Время правки и размер файла на диске: по ним видно, что файл изменился вне редактора.
/// `None` - файла нет или он не читается.
pub(super) fn stamp(path: &Path) -> Option<Stamp> {
    let file = fs::metadata(path).ok()?;

    Some((file.modified().ok(), file.len()))
}

/// Имя из строки ввода: без пустых частей, без `.` и `..`; косая черта внутри имени и в конце
/// допустима, только если `nested`. `None` - имя не годится.
fn name(typed: &str, nested: bool) -> Option<&str> {
    let name = typed.strip_suffix('/').filter(|_| nested).unwrap_or(typed);
    let parts = || name.split('/');
    let plain = parts().all(|part| !part.is_empty() && part != "." && part != "..");

    (plain && (nested || parts().count() == 1)).then_some(name)
}

fn failure(path: &Path, error: io::Error) -> String {
    format!("{}: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_name_stays_inside_its_directory() {
        assert_eq!(name("a.rs", false), Some("a.rs"));
        assert_eq!(name("dir/a.rs", true), Some("dir/a.rs"));
        assert_eq!(name("dir/", true), Some("dir"));
        assert_eq!(name("dir/a.rs", false), None);
        assert_eq!(name("dir/", false), None);
        assert_eq!(name("", true), None);
        assert_eq!(name("/", true), None);
        assert_eq!(name("../a", true), None);
        assert_eq!(name("a//b", true), None);
        assert_eq!(name("/etc/passwd", true), None);
        assert_eq!(name(".", false), None);
    }
}
