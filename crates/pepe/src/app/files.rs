//! Файлы проекта на диске: сверка дерева и открытых файлов с диском, создание,
//! переименование и удаление из панели файлов.

use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
    thread,
};

use pepe_core::{Buffer, Command, Editor};

use super::{App, Ask, Event, Prompt, Stamp};
use crate::{
    process::{self, LOCAL},
    settings,
};

/// Путь `path` после переезда `old` в `new`; `None` - путь не внутри `old`.
pub(super) fn moved(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(old).ok()?;

    // Путь самого файла совпадает с прежним целиком: остатка нет.
    Some(match rest.as_os_str().is_empty() {
        true => new.to_owned(),
        false => new.join(rest),
    })
}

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
            let dirs = std::iter::once(self.tree.root().to_owned())
                .chain(open.map(|node| node.path.clone()))
                .collect();
            self.list_all(dirs);
        }
        let tabs: Vec<usize> = (0..self.tabs.len()).collect();
        self.recheck_all(&tabs);
        self.heads();
    }

    /// Файл изменился на диске: вкладка получает новый текст, если с момента сверки её текст
    /// не правили и несохранённых правок в ней нет.
    /// С `force` текст заменяется и при несохранённых правках: их выбрали стереть.
    pub(super) fn reloaded(
        &mut self,
        buffer: Buffer,
        state: u64,
        stamp: Option<Stamp>,
        force: bool,
    ) {
        let Some(index) = self.tab_of(buffer.path()) else {
            return;
        };
        let editor = &self.tabs[index];
        let kept = editor.state() != state || editor.is_dirty();
        if kept && !force {
            return;
        }
        self.file_ops.disk.remove(buffer.path());
        // Отметка диска меняется вместе с текстом: вкладка, не принявшая новый текст, при
        // сохранении предупредит, что файл изменён.
        match stamp {
            Some(stamp) => self.file_ops.stamps.insert(buffer.path().to_owned(), stamp),
            None => self.file_ops.stamps.remove(buffer.path()),
        };
        // Тот же текст (`touch`, форматтер без перемен) история отмены и свёртки переживают.
        if self.tabs[index].buffer().same_text(&buffer) {
            return;
        }
        // Вкладка остаётся с прежним текстом, а отметка новая: файл не перечитывается на каждое
        // событие диска.
        if !buffer.is_supported() {
            let name = buffer.path().display();

            return self.say(format!(
                "{name}: файл на диске больше не текст, вкладка не обновлена"
            ));
        }
        log!("перечитан с диска {}", buffer.path().display());
        self.tabs[index].apply(Command::Reload(buffer));
        self.text_changed(index);
        self.blame(index);
        if settings::path().as_deref() == Some(self.tabs[index].buffer().path()) {
            self.configure(index);
        }
        if index == self.active {
            // Вхождения поиска относились к прежнему тексту.
            if self
                .find
                .prompt
                .as_ref()
                .is_some_and(|prompt| prompt.ask == Ask::Find)
            {
                self.dismiss();
            }
            self.painter.forget_rows();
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
        self.file_ops.doomed = None;
        self.file_ops.target = self.base();
        self.find.prompt = Some(Prompt::new(Ask::Create, String::new()));
        self.redraw();
    }

    /// F2 в панели файлов: строка ввода нового имени выбранной строки.
    pub(super) fn ask_rename(&mut self) {
        let node = self
            .tree
            .selected()
            .and_then(|row| self.tree.nodes().get(row));
        self.file_ops.doomed = None;
        if let Some(node) = node {
            self.file_ops.target = node.path.clone();
            self.find.prompt = Some(Prompt::new(Ask::Rename, node.name().into_owned()));
            self.redraw();
        }
    }

    /// Создаёт файл или каталог с именем из строки ввода: имя с косой чертой в конце - каталог.
    pub(super) fn create(&mut self) {
        let Some(prompt) = self.find.prompt.take() else {
            return;
        };
        let Some(name) = name(&prompt.field.text, true) else {
            return self.say(format!("имя \"{}\" не годится", prompt.field.text));
        };
        let (path, dir) = (
            self.file_ops.target.join(name),
            prompt.field.text.ends_with('/'),
        );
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
        let Some(prompt) = self.find.prompt.take() else {
            return;
        };
        let Some(name) = name(&prompt.field.text, false) else {
            return self.say(format!("имя \"{}\" не годится", prompt.field.text));
        };
        let old = self.file_ops.target.clone();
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
        if self.file_ops.doomed.as_ref() != Some(&path) {
            self.say(format!(
                "убрать \"{name}\" в корзину? Delete ещё раз - убрать"
            ));
            self.file_ops.doomed = Some(path);
            return;
        }
        self.file_ops.doomed = None;
        self.file(move || {
            let trash = [OsStr::new("trash"), OsStr::new("--"), path.as_os_str()];
            match process::call("gio", &trash, None, None, LOCAL) {
                Ok(_) => Ok(Filed::Gone(path.clone())),
                Err(reason) => Err(format!("корзина: {}: {reason}", path.display())),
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

    /// Читает заново ближайший показанный в дереве каталог над `path`: после создания,
    /// переименования или удаления. Новые промежуточные каталоги лежат под ним.
    fn relist(&mut self, path: &Path) {
        let root = self.tree.root();
        let shown = |dir: &Path| {
            dir == root || (self.tree.nodes().iter()).any(|node| node.open && node.path == dir)
        };
        let nearest = (path.ancestors().skip(1))
            .take_while(|dir| dir.starts_with(root))
            .find(|dir| shown(dir));
        if let Some(dir) = nearest.map(Path::to_owned) {
            self.list_all(vec![dir]);
        }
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
                self.history.moved(&old, &new);
                for index in 0..self.tabs.len() {
                    let path = self.tabs[index].buffer().path().to_owned();
                    let Some(moved) = moved(&path, &old, &new) else {
                        continue;
                    };
                    // Вид и отметка диска переезжают на новый путь, остальное о прежнем
                    // забывается и для нового считается заново.
                    if let Some(mut view) = self.views.remove(&path) {
                        // Страницы PDF рисуются для прежнего пути: после переезда их просят заново.
                        if let super::view::View::Pdf(pdf) = &mut view {
                            pdf.forget_requests();
                        }
                        self.views.insert(moved.clone(), view);
                    }
                    if let Some(stamp) = self.file_ops.stamps.remove(&path) {
                        self.file_ops.stamps.insert(moved.clone(), stamp);
                    }
                    self.forget_path(&path);
                    // Замечания проверок прежнего пути снимаются: новый путь проверяется
                    // заново из `text_changed`.
                    self.checks.checked.remove(&path);
                    self.remerge(&path);
                    self.tabs[index].apply(Command::Retarget(moved));
                    self.text_changed(index);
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
                    self.remove_tab(index);
                }
                if !doomed.is_empty() {
                    self.settle();
                }
                self.relist(&path);
            }
        }
        self.redraw();
    }

    /// Отметка диска файла `path` прочитана; `None` - файла нет.
    pub(super) fn stamped(&mut self, path: PathBuf, stamp: Option<Stamp>) {
        match stamp {
            Some(stamp) => self.file_ops.stamps.insert(path, stamp),
            None => self.file_ops.stamps.remove(&path),
        };
    }

    /// Файлы записаны: вкладки записанных помечаются сохранёнными; возвращает отказ записи.
    pub(super) fn saved(&mut self, saved: Vec<(PathBuf, Result<u64, String>)>) -> Option<String> {
        let (written, failure) = super::status::tally(saved);
        for (path, state) in written {
            // Вкладку закрыли, пока файл писался.
            let Some(index) = self.tab_of(&path) else {
                continue;
            };
            self.tabs[index].apply(Command::Saved(state));
            log!("записан {}", path.display());
            // Записанный текст и есть файл на диске: вопрос о нём снят.
            self.file_ops.disk.remove(&path);
            self.check_soon(index);
            self.blame(index);
            // Правка, набранная за время записи, на диск не попала: настройки применит её
            // сохранение.
            let written = !self.tabs[index].is_dirty();
            if written && settings::path().as_deref() == Some(&path) {
                self.configure(index);
            }
        }
        self.redraw();

        failure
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

/// Действия с файлами: что создаётся или удаляется, отметки диска, вопросы о переменах на диске.
#[derive(Default)]
pub(super) struct FileOps {
    /// Каталог, в котором строка ввода создаёт новое, либо путь, который она переименовывает.
    pub(super) target: PathBuf,
    /// Путь, удаление которого ждёт второго нажатия Delete.
    pub(super) doomed: Option<PathBuf>,
    /// Вкладка файла с правками, закрытие которой уже предупредило: второе закрывает.
    pub(super) closing: Option<PathBuf>,
    /// Отметки диска об открытых файлах: какими редактор их прочёл или записал.
    pub(super) stamps: HashMap<PathBuf, Stamp>,
    /// Файлы, которые редактор начал записывать, и когда: их события диска - свои.
    pub(super) writing: HashMap<PathBuf, std::time::Instant>,
    /// Что случилось на диске с файлами вкладок, о чём ещё не спросили.
    pub(super) disk: HashMap<PathBuf, super::disk::Disk>,
    /// Выбранная кнопка вопроса о файле.
    pub(super) answer_at: usize,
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

    #[test]
    fn moved_directory_takes_its_tabs_along() {
        let (mut app, _events) = crate::app::tests::with_tab("moved.rs", "fn a() {}\n");
        let path = app.tabs[0].buffer().path().to_owned();
        let old = path.parent().unwrap().to_owned();
        let new = PathBuf::from("/pepe-renamed");
        app.file_ops.stamps.insert(path.clone(), (None, 7));
        app.parsed.entry(path.clone()).or_default();
        app.filed(Filed::Moved(old, new.clone()));
        let moved = new.join(path.file_name().unwrap());
        assert_eq!(app.tabs[0].buffer().path(), moved);
        assert_eq!(app.file_ops.stamps.get(&moved), Some(&(None, 7)));
        assert!(!app.file_ops.stamps.contains_key(&path));
        assert!(!app.parsed.contains_key(&path));
    }

    #[test]
    fn gone_directory_closes_only_clean_tabs() {
        let (mut app, _events) = crate::app::tests::with_tab("gone.rs", "a\n");
        let dir = app.tabs[0].buffer().path().parent().unwrap().to_owned();
        let other = dir.join(format!("pepe-files-{}-edited.rs", std::process::id()));
        fs::write(&other, "a\n").unwrap();
        let mut edited = Editor::new(Buffer::open(&other).unwrap());
        fs::remove_file(&other).unwrap();
        edited.apply(Command::Insert("b".into()));
        assert!(edited.is_dirty());
        app.tabs.push(edited);
        app.filed(Filed::Gone(dir));
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[0].buffer().path(), other);
    }
}
