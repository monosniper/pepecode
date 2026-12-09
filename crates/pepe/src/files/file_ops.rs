//! Файлы проекта на диске: сверка дерева и открытых файлов с диском, создание,
//! переименование и удаление из панели файлов.

use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
};

use pepe_core::{Buffer, Command, Editor};

use crate::text::{Phrase, Text, t};
use crate::{
    app::{App, Event},
    files::{
        file_moves::{Job, Take, Transfer},
        file_undo::{Ran, Step, about, mark},
        save::Stamp,
    },
    search::prompt::{Ask, Prompt},
};
use crate::{
    chrome::settings,
    infra::util::{self, moved},
};

/// Что сделано с файлом или каталогом на диске.
pub enum Filed {
    /// Создан файл или каталог (`true`); шаги отмены.
    Made(PathBuf, bool, Vec<Step>),
    /// Места назначения переноса или копирования проверены.
    Checked(Transfer),
    /// Перенесено или скопировано (`copy`): пары прежнего и нового пути, отказы.
    Carried {
        copy: bool,
        pairs: Vec<(PathBuf, PathBuf)>,
        failed: Vec<String>,
        undo: Vec<Step>,
    },
    /// Убран в корзину; шаги отмены.
    Gone(PathBuf, Vec<Step>),
    /// Отмена или повтор сделаны.
    Undone(Ran),
}

impl App {
    /// Окно получило фокус: каталоги дерева и открытые файлы сверяются с диском. Так в редактор
    /// попадает сделанное вне его: в терминале, другой программой, агентом.
    pub(crate) fn sync(&mut self) {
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
    pub(crate) fn reloaded(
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

            return self.say(Phrase::NoLongerText(&name).to_string());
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
            if self.find.asking(&[Ask::Find]) {
                self.dismiss();
            }
            self.painter.forget_rows();
            self.redraw();
        }
    }

    /// Каталог, в котором создаётся новое: выбранный в дереве каталог, каталог выбранного файла
    /// либо корень проекта.
    pub(crate) fn base(&self) -> PathBuf {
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

    /// Новый файл или папка (`folder`): поле имени в строке дерева под выбранным каталогом
    /// (каталогом выбранного файла, корнем); свёрнутый каталог раскрывается.
    pub(crate) fn ask_create(&mut self, folder: bool) {
        if !self.has_project() {
            return;
        }
        self.dismiss();
        let base = self.base();
        let row = self.tree.nodes().iter().position(|node| node.path == base);
        match row {
            Some(row) => {
                if !self.tree.nodes()[row].open
                    && let Some(dir) = self.tree.toggle(row).map(Path::to_owned)
                {
                    self.list(dir, false);
                }
                self.tree.select(row);
                // Под каталогом - строки поля и ошибки.
                self.tree.reveal(self.tree_page() - 2.0, 0.0);
            }
            None => {
                self.tree.scroll(-self.tree.top(), self.tree_page());
            }
        }
        (self.file_ops.target, self.file_ops.folder) = (base, folder);
        self.file_ops.error = None;
        self.find.listing = false;
        self.find.prompt = Some(Prompt::new(Ask::Create, String::new()));
        self.redraw();
    }

    /// Shift+F6 в панели файлов: поле нового имени в строке выбранного, имя без расширения
    /// выделено.
    pub(crate) fn ask_rename(&mut self) {
        let node = self
            .tree
            .selected()
            .and_then(|row| self.tree.nodes().get(row));
        let Some((path, name, dir)) =
            node.map(|node| (node.path.clone(), node.name().into_owned(), node.dir))
        else {
            return;
        };
        self.dismiss();
        self.file_ops.target = path;
        self.file_ops.error = None;
        let mut prompt = Prompt::new(Ask::Rename, name);
        prompt.field.anchor = Some(0);
        prompt.field.caret = stem(&prompt.field.text, dir);
        self.find.prompt = Some(prompt);
        self.redraw();
    }

    /// Enter в поле имени: создаёт файл или папку в фоне; имя с косой чертой в конце - папка,
    /// косая черта внутри - вложенные папки. Занятое имя и негодное - ошибкой под полем.
    pub(crate) fn create(&mut self) {
        let Some(typed) = (self.find.prompt.as_ref()).map(|prompt| prompt.field.text.clone())
        else {
            return;
        };
        let Some(name) = name(&typed, true) else {
            return self.refuse(&typed);
        };
        let (path, dir) = (
            self.file_ops.target.join(name),
            self.file_ops.folder || typed.ends_with('/'),
        );
        if self.in_tree(&path) {
            return self.refuse_taken(&path);
        }
        self.file(move || {
            let top = (path.ancestors())
                .take_while(|path| path.symlink_metadata().is_err())
                .last()
                .unwrap_or(&path)
                .to_owned();
            let made = if dir {
                fs::create_dir_all(&path)
            } else {
                (path.parent().map_or(Ok(()), fs::create_dir_all))
                    .and_then(|()| OpenOptions::new().write(true).create_new(true).open(&path))
                    .map(|_| ())
            };

            made.map(|()| {
                let mark = mark(&top);
                Filed::Made(path.clone(), dir, vec![Step::Trash { path: top, mark }])
            })
            .map_err(|error| refusal(&path, &error))
        });
    }

    /// Enter в поле нового имени: переименование - перенос в ту же папку под новым именем.
    pub(crate) fn rename(&mut self) {
        let Some(typed) = (self.find.prompt.as_ref()).map(|prompt| prompt.field.text.clone())
        else {
            return;
        };
        let Some(name) = name(&typed, false) else {
            return self.refuse(&typed);
        };
        let old = self.file_ops.target.clone();
        let new = old.with_file_name(name);
        if new == old {
            return self.dismiss();
        }
        if self.in_tree(&new) {
            return self.refuse_taken(&new);
        }
        let jobs = vec![Job {
            from: old,
            to: new,
            take: Take::Free,
        }];
        self.relocate(Transfer { copy: false, jobs });
    }

    /// Сделанное полем имени готово: поле закрывается, если оно ещё открыто.
    fn close_name(&mut self) {
        if self.find.asking(&[Ask::Create, Ask::Rename]) {
            self.dismiss();
        }
    }

    /// Путь уже есть в дереве.
    fn in_tree(&self, path: &Path) -> bool {
        self.tree.nodes().iter().any(|node| node.path == path)
    }

    /// Негодное имя `typed`: ошибка под полем.
    fn refuse(&mut self, typed: &str) {
        self.file_ops.error = Some(match typed.is_empty() {
            true => t(Text::NeedName).into(),
            false => Phrase::BadName(&typed).to_string(),
        });
        self.redraw();
    }

    fn refuse_taken(&mut self, path: &Path) {
        let error = io::Error::from(io::ErrorKind::AlreadyExists);
        self.file_ops.error = Some(refusal(path, &error));
        self.redraw();
    }

    /// Отказ создать или переименовать: под полем имени, если оно ещё открыто, иначе - в
    /// строке статуса.
    pub(crate) fn refused(&mut self, error: String) {
        if !self.find.asking(&[Ask::Create, Ask::Rename]) {
            return self.fail(error);
        }
        self.file_ops.error = Some(error);
        self.redraw();
    }

    /// Delete в панели файлов: окошко спрашивает, убрать ли выбранное в корзину. Файл с
    /// несохранёнными правками не удаляется.
    pub(crate) fn trash(&mut self) {
        let node = self
            .tree
            .selected()
            .and_then(|row| self.tree.nodes().get(row));
        let Some((path, name, dir)) =
            node.map(|node| (node.path.clone(), node.name().into_owned(), node.dir))
        else {
            return;
        };
        let dirty = self
            .tabs
            .iter()
            .any(|editor| editor.is_dirty() && editor.buffer().path().starts_with(&path));
        if dirty {
            return self.say(Phrase::UnsavedIn(&name).to_string());
        }
        self.ask_trash(path, dir);
    }

    /// Убирает `path` в корзину в фоновом потоке.
    pub(crate) fn trash_now(&mut self, path: PathBuf) {
        self.file(move || {
            let uri = crate::platform::trash(&path)?;
            let undo = uri.map(|uri| Step::Restore {
                path: path.clone(),
                uri,
            });
            Ok(Filed::Gone(path, undo.into_iter().collect()))
        });
    }

    /// Выполняет работу с диском в фоновом потоке; итог приходит событием `Filed`.
    pub(crate) fn file(&mut self, work: impl FnOnce() -> Result<Filed, String> + Send + 'static) {
        let proxy = self.proxy.clone();
        proxy.spawn(move || Event::Filed(work()));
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
    pub(crate) fn filed(&mut self, filed: Filed) {
        match filed {
            Filed::Made(path, dir, undo) => {
                log!("создан {}", path.display());
                let what = Phrase::Act {
                    act: Text::ActCreating,
                    name: &util::name(&path),
                }
                .to_string();
                self.file_ops.history.record(what, undo);
                self.close_name();
                self.relist(&path);
                self.tree.choose(path.clone());
                if !dir {
                    self.go(path, None);
                }
            }
            Filed::Checked(transfer) => self.proceed(transfer),
            Filed::Carried {
                copy,
                pairs,
                failed,
                undo,
            } => {
                let what = match (copy, &pairs[..]) {
                    (true, _) => about(Text::ActCopying, &pairs),
                    (false, [(old, new)]) if old.parent() == new.parent() => {
                        about(Text::ActRenaming, &pairs)
                    }
                    (false, _) => about(Text::ActMoving, &pairs),
                };
                self.file_ops.history.record(what, undo);
                for (old, new) in &pairs {
                    match copy {
                        true => log!("скопирован {} в {}", old.display(), new.display()),
                        false => {
                            log!("перенесён {} в {}", old.display(), new.display());
                            self.follow_move(old, new);
                            self.relist(old);
                        }
                    }
                    self.relist(new);
                }
                // Открытый поиск файла по имени ищет уже среди новых путей.
                if !pairs.is_empty() && self.find.asking(&[Ask::File]) {
                    self.index();
                }
                self.tree
                    .choose_all(pairs.into_iter().map(|(_, new)| new).collect());
                match failed.is_empty() {
                    true => self.close_name(),
                    false => self.refused(failed.join("; ")),
                }
            }
            Filed::Undone(ran) => self.undone(ran),
            Filed::Gone(path, undo) => {
                log!("убран в корзину {}", path.display());
                let what = Phrase::Act {
                    act: Text::ActDeleting,
                    name: &util::name(&path),
                }
                .to_string();
                self.file_ops.history.record(what, undo);
                // Вкладка, в которой за время удаления появились правки, остаётся: её текст
                // больше нигде не лежит.
                let gone = |editor: &Editor| {
                    !editor.is_dirty() && editor.buffer().path().starts_with(&path)
                };
                let doomed: Vec<PathBuf> = (self.tabs.iter())
                    .filter(|editor| gone(editor))
                    .map(|editor| editor.buffer().path().to_owned())
                    .collect();
                if !doomed.is_empty() {
                    self.drop_tabs(&doomed);
                }
                self.relist(&path);
            }
        }
        self.redraw();
    }

    /// Путь `old` переехал в `new` (перенос, переименование): вкладки файлов под ним едут за
    /// путём с правками, история переходов, слежка и раскрытые папки - тоже.
    fn follow_move(&mut self, old: &Path, new: &Path) {
        self.history.moved(old, new);
        if let Some(watcher) = &mut self.watcher {
            watcher.moved(old, new);
        }
        let opened = (self.tree.nodes().iter())
            .filter(|node| node.open)
            .filter_map(|node| moved(&node.path, old, new));
        self.session.unfold.extend(opened);
        self.tree.moved(old, new);
        // Найденное в панели ведёт к новому пути.
        for hit in &mut self.find.hits {
            if let crate::search::prompt::Aim::File { path, .. } = &mut hit.aim
                && let Some(moved) = moved(path, old, new)
            {
                *path = moved;
            }
        }
        for index in 0..self.tabs.len() {
            let path = self.tabs[index].buffer().path().to_owned();
            let Some(moved) = moved(&path, old, new) else {
                continue;
            };
            // Вид и отметка диска переезжают на новый путь, остальное о прежнем
            // забывается и для нового считается заново.
            if let Some(mut view) = self.views.remove(&path) {
                // Страницы PDF рисуются для прежнего пути: после переезда их просят заново.
                if let crate::viewers::View::Pdf(pdf) = &mut view {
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
    }

    /// Отметка диска файла `path` прочитана; `None` - файла нет.
    pub(crate) fn stamped(&mut self, path: PathBuf, stamp: Option<Stamp>) {
        match stamp {
            Some(stamp) => self.file_ops.stamps.insert(path, stamp),
            None => self.file_ops.stamps.remove(&path),
        };
    }

    /// Файлы записаны: вкладки записанных помечаются сохранёнными; возвращает отказ записи.
    pub(crate) fn saved(
        &mut self,
        saved: Vec<(PathBuf, Result<u64, crate::files::save::Refused>)>,
    ) -> Option<String> {
        let (written, changed, failure) = crate::chrome::status::tally(saved);
        // Файл изменён на диске вне редактора: вопрос, брать ли его текст или писать поверх.
        for path in changed {
            self.file_ops
                .disk
                .insert(path, crate::files::disk_changes::Disk::Changed);
        }
        let mut clean = Vec::new();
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
            if written {
                clean.push(path);
            }
        }
        self.forget_rescued(clean);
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

/// Конец имени без расширения (номер символа); у папки и имени без точки - конец имени.
fn stem(name: &str, dir: bool) -> usize {
    let count = name.chars().count();
    match name.rfind('.').filter(|&dot| dot > 0 && !dir) {
        Some(dot) => name[..dot].chars().count(),
        None => count,
    }
}

/// Отказ создать или переименовать в `path` для строки под полем имени.
fn refusal(path: &Path, error: &io::Error) -> String {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into());
    match error.kind() {
        io::ErrorKind::AlreadyExists => Phrase::Exists(&name).to_string(),
        io::ErrorKind::PermissionDenied => t(Text::NoWriteRights).into(),
        _ => error.to_string(),
    }
}

/// Поле имени для отрисовки в дереве: открыто ли оно, в какой строке и с какой ошибкой.
pub(crate) fn tree_edit<'a>(
    prompt: Option<&'a Prompt>,
    ops: &'a FileOps,
    tree: &pepe_core::Tree,
) -> Option<crate::paint::TreeEdit<'a>> {
    let prompt = prompt.filter(|prompt| matches!(prompt.ask, Ask::Create | Ask::Rename))?;
    let row = tree.nodes().iter().position(|node| node.path == ops.target);
    let (at, new, depth) = match prompt.ask {
        Ask::Rename => (row?, None, tree.nodes()[row?].depth),
        _ => match row {
            Some(row) => (row + 1, Some(ops.folder), tree.nodes()[row].depth + 1),
            None => (0, Some(ops.folder), 0),
        },
    };

    Some(crate::paint::TreeEdit {
        at,
        new,
        depth,
        input: prompt.field.input(),
        error: ops.error.as_deref(),
    })
}

/// Действия с файлами: что создаётся или удаляется, отметки диска, вопросы о переменах на диске.
#[derive(Default)]
pub(crate) struct FileOps {
    /// Каталог, в котором поле имени создаёт новое, либо путь, который оно переименовывает.
    pub(crate) target: PathBuf,
    /// Поле имени создаёт папку.
    pub(crate) folder: bool,
    /// Ошибка под полем имени.
    pub(crate) error: Option<String>,
    /// Вкладки, которые закроются после записи их файлов.
    pub(crate) closing: Vec<PathBuf>,
    /// Отметки диска об открытых файлах: какими редактор их прочёл или записал.
    pub(crate) stamps: HashMap<PathBuf, Stamp>,
    /// Файлы, которые редактор начал записывать, и когда: их события диска - свои.
    pub(crate) writing: HashMap<PathBuf, std::time::Instant>,
    /// Что случилось на диске с файлами вкладок, о чём ещё не спросили.
    pub(crate) disk: HashMap<PathBuf, crate::files::disk_changes::Disk>,
    /// Выбранная кнопка вопроса о файле; `None` - основная.
    pub(crate) answer_at: Option<usize>,
    /// Скопированное или вырезанное (`true`) в дереве до вставки.
    pub(crate) clip: Option<(Vec<PathBuf>, bool)>,
    /// Отмена и повтор действий с файлами.
    pub(crate) history: crate::files::file_undo::History,
}

impl FileOps {
    /// Вырезанное до вставки.
    pub(crate) fn cut(&self) -> &[PathBuf] {
        match &self.clip {
            Some((paths, true)) => paths,
            _ => &[],
        }
    }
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

    /// Окно с проектом `/p`: каталог `src/` и файл `a.rs`.
    fn project() -> App {
        let (mut app, _events) = crate::app::tests::headless();
        app.tree = pepe_core::Tree::new(PathBuf::from("/p"));
        let entries = ["src/", "a.rs"].map(|name| pepe_core::Entry {
            name: name.trim_end_matches('/').into(),
            dir: name.ends_with('/'),
        });
        app.tree.list(Path::new("/p"), entries.into());

        app
    }

    #[test]
    fn new_name_field_stands_in_the_tree_and_shows_refusals_under_itself() {
        let mut app = project();
        app.tree.select(1);
        app.ask_create(true);
        let edit = tree_edit(app.find.prompt.as_ref(), &app.file_ops, &app.tree).unwrap();
        // Каталог выбранного файла - корень: поле в первой строке, папка.
        assert_eq!((edit.at, edit.new, edit.depth), (0, Some(true), 0));
        assert!(app.status_prompt().is_none());
        app.find.prompt.as_mut().unwrap().field.set("a.rs".into());
        app.create();
        assert_eq!(
            app.file_ops.error.as_deref(),
            Some("a.rs уже есть в этой папке")
        );
        assert!(app.find.asking(&[Ask::Create]));
        let edit = tree_edit(app.find.prompt.as_ref(), &app.file_ops, &app.tree).unwrap();
        assert_eq!(edit.error, Some("a.rs уже есть в этой папке"));
        // Правка имени снимает ошибку.
        app.refresh();
        assert!(app.file_ops.error.is_none());
        app.find.prompt.as_mut().unwrap().field.set("../x".into());
        app.create();
        assert_eq!(
            app.file_ops.error.as_deref(),
            Some("имя \"../x\" не годится")
        );
        // Отказ диска приходит под открытое поле, без него - в строку статуса.
        app.refused("нет прав на запись в эту папку".into());
        assert_eq!(
            app.file_ops.error.as_deref(),
            Some("нет прав на запись в эту папку")
        );
        app.dismiss();
        app.refused("корзина: отказ".into());
        assert!(app.file_ops.error.as_deref() != Some("корзина: отказ"));
    }

    #[test]
    fn rename_field_takes_the_row_with_the_name_stem_selected() {
        let mut app = project();
        app.tree.select(1);
        app.ask_rename();
        let edit = tree_edit(app.find.prompt.as_ref(), &app.file_ops, &app.tree).unwrap();
        assert_eq!((edit.at, edit.new), (1, None));
        assert_eq!(edit.input.selection, Some((0, 1)));
        // Тот же путь - поле просто закрывается; занятое имя - ошибка под полем.
        app.rename();
        assert!(app.find.prompt.is_none());
        app.ask_rename();
        app.find.prompt.as_mut().unwrap().field.set("src".into());
        app.rename();
        assert_eq!(
            app.file_ops.error.as_deref(),
            Some("src уже есть в этой папке")
        );
        assert_eq!(stem("archive.tar.gz", false), 11);
        assert_eq!((stem(".env", false), stem("a.b", true)), (4, 3));
    }

    #[test]
    fn made_file_opens_and_takes_the_keys_from_the_tree() {
        let mut app = project();
        app.browsing = true;
        app.filed(Filed::Made(PathBuf::from("/p/new.rs"), false, Vec::new()));
        assert!(!app.browsing);
    }

    #[test]
    fn moved_directory_takes_its_tabs_along() {
        let (mut app, _events) = crate::app::tests::with_tab("moved.rs", "fn a() {}\n");
        let path = app.tabs[0].buffer().path().to_owned();
        let old = path.parent().unwrap().to_owned();
        let new = PathBuf::from("/pepe-renamed");
        app.file_ops.stamps.insert(path.clone(), (None, 7));
        app.known.entry(path.clone()).or_default();
        app.filed(Filed::Carried {
            copy: false,
            pairs: vec![(old, new.clone())],
            failed: Vec::new(),
            undo: Vec::new(),
        });
        let moved = new.join(path.file_name().unwrap());
        assert_eq!(app.tabs[0].buffer().path(), moved);
        assert_eq!(app.file_ops.stamps.get(&moved), Some(&(None, 7)));
        assert!(!app.file_ops.stamps.contains_key(&path));
        assert!(!app.known.contains_key(&path));
    }

    #[test]
    fn gone_directory_closes_only_clean_tabs() {
        let (mut app, _events) = crate::app::tests::headless();
        let dir = crate::infra::util::TempDir::new("files");
        let (clean, other) = (dir.join("gone.rs"), dir.join("edited.rs"));
        fs::write(&clean, "a\n").unwrap();
        fs::write(&other, "a\n").unwrap();
        app.tabs.push(Editor::new(Buffer::open(&clean).unwrap()));
        let mut edited = Editor::new(Buffer::open(&other).unwrap());
        edited.apply(Command::Insert("b".into()));
        assert!(edited.is_dirty());
        app.tabs.push(edited);
        app.filed(Filed::Gone(dir.to_path_buf(), Vec::new()));
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[0].buffer().path(), other);
    }
}
