//! Файлы проекта на диске: сверка дерева и открытых файлов с диском, создание,
//! переименование и удаление из панели файлов.

use std::{
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
    process::Command as Process,
    thread,
};

use pepe_core::Buffer;

use super::{App, Ask, Event, Prompt, project::after_close};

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
            self.list(self.tree.root().to_owned());
            dirs.into_iter().for_each(|dir| self.list(dir));
        }
        // Файл с несохранёнными правками не перечитывается: правки важнее.
        let clean = self.tabs.iter().filter(|editor| !editor.is_dirty());
        for editor in clean.filter(|editor| editor.buffer().is_supported()) {
            let (text, state, proxy) = (
                editor.buffer().snapshot(),
                editor.state(),
                self.proxy.clone(),
            );
            thread::spawn(move || {
                let mut ours = Vec::new();
                // Запись в память не отказывает.
                let _ = text.write_to(&mut ours);
                // Файл, который не читается, остаётся в редакторе как был.
                let changed = fs::read(text.path()).is_ok_and(|disk| disk != ours);
                if let Some(buffer) = changed.then(|| Buffer::open(text.path()).ok()).flatten() {
                    // Ошибка отправки означает, что цикл событий уже завершён.
                    let _ = proxy.send_event(Event::Reloaded(buffer, state));
                }
            });
        }
    }

    /// Файл изменился на диске: вкладка получает новый текст, если с момента сверки её текст
    /// не правили.
    pub(super) fn reloaded(&mut self, buffer: Buffer, state: u64) {
        let Some(index) = self.tab_of(buffer.path()) else {
            return;
        };
        if self.tabs[index].state() != state || !buffer.is_supported() {
            return;
        }
        log!("перечитан с диска {}", buffer.path().display());
        self.tabs[index].reload(buffer);
        self.highlight(index);
        if index == self.active {
            self.dismiss();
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

    /// Переименовывает выбранное в имя из строки ввода. Занятое имя не затирается.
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
                Ok(output) => Err(String::from_utf8_lossy(&output.stderr).trim().to_owned()),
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

    /// Работа с диском завершена: дерево и вкладки приводятся к новому состоянию диска.
    pub(super) fn filed(&mut self, filed: Filed) {
        let parent = |path: &Path| path.parent().map(Path::to_owned);
        match filed {
            Filed::Made(path, dir) => {
                log!("создан {}", path.display());
                parent(&path).into_iter().for_each(|dir| self.list(dir));
                if !dir {
                    self.open_file(path);
                }
            }
            Filed::Moved(old, new) => {
                log!("переименован {} в {}", old.display(), new.display());
                for index in 0..self.tabs.len() {
                    let path = self.tabs[index].buffer().path();
                    if let Ok(rest) = path.strip_prefix(&old) {
                        // Путь самого файла совпадает с прежним целиком: остатка нет.
                        let moved = if rest.as_os_str().is_empty() {
                            new.clone()
                        } else {
                            new.join(rest)
                        };
                        self.colors.remove(path);
                        self.tabs[index].retarget(moved);
                        self.highlight(index);
                    }
                }
                parent(&old).into_iter().for_each(|dir| self.list(dir));
            }
            Filed::Gone(path) => {
                log!("убран в корзину {}", path.display());
                for index in (0..self.tabs.len()).rev() {
                    if self.tabs[index].buffer().path().starts_with(&path) {
                        let closed = self.tabs.remove(index);
                        self.colors.remove(closed.buffer().path());
                        self.pictures.remove(closed.buffer().path());
                        self.active = after_close(self.active, index, self.tabs.len());
                    }
                }
                self.settle();
                parent(&path).into_iter().for_each(|dir| self.list(dir));
            }
        }
        self.redraw();
    }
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
