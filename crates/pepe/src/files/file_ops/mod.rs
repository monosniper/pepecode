//! Файлы проекта на диске: сверка дерева и открытых файлов с диском, удаление из панели файлов
//! и последствия переезда пути; создание и переименование полем имени - `naming`.

use crate::app::FileEvent;
use crate::vcs::Git;
use std::path::{Path, PathBuf};

use pepe_core::{Buffer, Command, Editor};

use crate::text::{Phrase, Text};
use crate::{
    app::{App, Event},
    files::{
        file_moves::Transfer,
        file_undo::{Step, UndoOutcome, about},
        save::Stamp,
    },
    search::prompt::PromptKind,
};
use crate::{
    chrome::settings,
    infra::util::{self, moved},
};

mod naming;

pub(crate) use naming::tree_edit;

/// Что сделано с файлом или каталогом на диске.
pub enum FileOpResult {
    /// Создан файл или каталог (`true`); шаги отмены.
    Created(PathBuf, bool, Vec<Step>),
    /// Места назначения переноса или копирования проверены.
    DestinationsChecked(Transfer),
    /// Перенесено или скопировано (`copy`): пары прежнего и нового пути, отказы.
    Transferred {
        copy: bool,
        pairs: Vec<(PathBuf, PathBuf)>,
        failed: Vec<String>,
        undo: Vec<Step>,
    },
    /// Убран в корзину; шаги отмены.
    Trashed(PathBuf, Vec<Step>),
    /// Отмена или повтор сделаны.
    Undone(UndoOutcome),
}

impl App {
    /// Окно получило фокус: каталоги дерева и открытые файлы сверяются с диском. Так в редактор
    /// попадает сделанное вне его: в терминале или другой программой.
    pub(crate) fn sync(&mut self) {
        if self.files.has_project() {
            let open = self.files.tree.nodes().iter().filter(|node| node.open);
            let dirs = std::iter::once(self.files.tree.root().to_owned())
                .chain(open.map(|node| node.path.clone()))
                .collect();
            self.list_all(dirs);
        }
        let tabs: Vec<usize> = (0..self.tabs.len()).collect();
        self.recheck_all(&tabs);
        self.git(Git::Heads);
        self.git(Git::StatusSoon);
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
        let Some(index) = self.tabs.index_of(buffer.path()) else {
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

            return self.show_notice(Phrase::NoLongerText(&name).to_string());
        }
        log!("перечитан с диска {}", buffer.path().display());
        self.tabs[index].apply(Command::Reload(buffer));
        self.text_changed(index);
        self.ask_blame(index);
        if settings::path().as_deref() == Some(self.tabs[index].buffer().path()) {
            self.configure(index);
        }
        if index == self.tabs.active() {
            // Вхождения поиска относились к прежнему тексту.
            if self.find.asking(&[PromptKind::Find]) {
                self.dismiss();
            }
            self.painter.forget_rows();
            self.redraw();
        }
    }

    /// Delete в панели файлов: окошко спрашивает, убрать ли выбранное в корзину. Файл с
    /// несохранёнными правками не удаляется.
    pub(crate) fn trash(&mut self) {
        let node = self
            .files
            .tree
            .selected()
            .and_then(|row| self.files.tree.nodes().get(row));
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
            return self.show_notice(Phrase::UnsavedIn(&name).to_string());
        }
        self.ask_trash(path, dir);
    }

    /// Убирает `path` в корзину в фоновом потоке.
    pub(crate) fn trash_now(&mut self, path: PathBuf) {
        self.file(move || {
            let id = crate::platform::trash(&path)?;
            let undo = id.map(|id| Step::Restore {
                path: path.clone(),
                id,
            });
            Ok(FileOpResult::Trashed(path, undo.into_iter().collect()))
        });
    }

    /// Выполняет работу с диском в фоновом потоке; итог приходит событием `FileOp`.
    pub(crate) fn file(
        &mut self,
        work: impl FnOnce() -> Result<FileOpResult, String> + Send + 'static,
    ) {
        let proxy = self.proxy.clone();
        proxy.spawn(move || Event::File(FileEvent::FileOp(work())));
        self.redraw();
    }

    /// Читает заново ближайший показанный в дереве каталог над `path`: после создания,
    /// переименования или удаления. Новые промежуточные каталоги лежат под ним.
    fn reread_parent_dir(&mut self, path: &Path) {
        let root = self.files.tree.root();
        let shown = |dir: &Path| {
            dir == root
                || (self.files.tree.nodes().iter()).any(|node| node.open && node.path == dir)
        };
        let nearest = (path.ancestors().skip(1))
            .take_while(|dir| dir.starts_with(root))
            .find(|dir| shown(dir));
        if let Some(dir) = nearest.map(Path::to_owned) {
            self.list_all(vec![dir]);
        }
    }

    /// Работа с диском завершена: дерево и вкладки приводятся к новому состоянию диска.
    pub(crate) fn file_op_done(&mut self, filed: FileOpResult) {
        match filed {
            FileOpResult::Created(path, dir, undo) => {
                log!("создан {}", path.display());
                let what = Phrase::Act {
                    act: Text::ActCreating,
                    name: &util::name(&path),
                }
                .to_string();
                self.file_ops.history.record(what, undo);
                self.close_name();
                self.reread_parent_dir(&path);
                self.files.tree.choose(path.clone());
                if !dir {
                    self.go(path, None);
                }
            }
            FileOpResult::DestinationsChecked(transfer) => self.proceed(transfer),
            FileOpResult::Transferred {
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
                            self.reread_parent_dir(old);
                        }
                    }
                    self.reread_parent_dir(new);
                }
                // Открытый поиск файла по имени ищет уже среди новых путей.
                if !pairs.is_empty() && self.find.asking(&[PromptKind::File]) {
                    self.index();
                }
                self.files
                    .tree
                    .choose_all(pairs.into_iter().map(|(_, new)| new).collect());
                match failed.is_empty() {
                    true => self.close_name(),
                    false => self.refused(failed.join("; ")),
                }
            }
            FileOpResult::Undone(ran) => self.undone(ran),
            FileOpResult::Trashed(path, undo) => {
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
                self.reread_parent_dir(&path);
            }
        }
        self.redraw();
    }

    /// Путь `old` переехал в `new` (перенос, переименование): вкладки файлов под ним едут за
    /// путём с правками, история переходов, слежка и раскрытые папки - тоже.
    fn follow_move(&mut self, old: &Path, new: &Path) {
        self.history.moved(old, new);
        self.session.places_moved(old, new);
        if let Some(watcher) = &mut self.files.watcher {
            watcher.moved(old, new);
        }
        let opened = (self.files.tree.nodes().iter())
            .filter(|node| node.open)
            .filter_map(|node| moved(&node.path, old, new));
        self.files.unfold.extend(opened);
        self.files.tree.moved(old, new);
        // Найденное в панели ведёт к новому пути.
        self.find.hits_moved(|path| moved(path, old, new));
        for index in 0..self.tabs.len() {
            let path = self.tabs[index].buffer().path().to_owned();
            let Some(moved) = moved(&path, old, new) else {
                continue;
            };
            // Вид и отметка диска переезжают на новый путь, остальное о прежнем
            // забывается и для нового считается заново.
            self.viewers.moved(&path, moved.clone());
            if let Some(stamp) = self.file_ops.stamps.remove(&path) {
                self.file_ops.stamps.insert(moved.clone(), stamp);
            }
            self.forget_path(&path);
            // Замечания проверок прежнего пути снимаются: новый путь проверяется
            // заново из `text_changed`.
            self.lang.forget_checked_file(&path);
            self.remap_problems(&path);
            self.tabs[index].apply(Command::Retarget(moved));
            self.text_changed(index);
            self.ask_blame(index);
            self.ask_diff(index);
        }
    }

    /// Файлы записаны: вкладки записанных помечаются сохранёнными; возвращает отказ записи.
    pub(crate) fn saved(
        &mut self,
        saved: Vec<(PathBuf, Result<u64, crate::files::save::SaveError>)>,
    ) -> Option<String> {
        let (written, asked, failure) = crate::chrome::status::tally(saved);
        // Файл изменён на диске вне редактора: вопрос, брать ли его текст или писать поверх;
        // знака нет в кодировке файла: вопрос, сохранить ли в UTF-8.
        for (path, refused) in asked {
            match refused {
                crate::files::save::SaveError::Unencodable(sign) => self.unencodable(path, sign),
                _ => {
                    let changed = crate::files::disk_changes::DiskChange::Changed;
                    self.file_ops.disk.insert(path, changed);
                }
            }
        }
        let mut clean = Vec::new();
        for (path, state) in written {
            // Вкладку закрыли, пока файл писался.
            let Some(index) = self.tabs.index_of(&path) else {
                continue;
            };
            self.tabs[index].apply(Command::Saved(state));
            log!("записан {}", path.display());
            // Записанный текст и есть файл на диске: вопрос о нём снят.
            self.file_ops.disk.remove(&path);
            self.check_soon(index);
            // Ответы git о записанном файле и о проекте устарели, не дожидаясь слежки за диском.
            self.review.stale(Some(std::slice::from_ref(&path)));
            self.git(Git::StatusSoon);
            self.ask_blame(index);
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
        self.project(crate::project::welcome::Project::Rescue(
            crate::project::rescue::Rescue::Saved(clean),
        ));
        self.redraw();

        failure
    }
}

impl crate::files::FileOps {
    /// Отметка диска файла `path` прочитана; `None` - файла нет.
    pub(crate) fn stamp_read(&mut self, path: PathBuf, stamp: Option<Stamp>) {
        match stamp {
            Some(stamp) => self.stamps.insert(path, stamp),
            None => self.stamps.remove(&path),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Окно с проектом `/p`: каталог `src/` и файл `a.rs`.
    pub(super) fn project() -> App {
        let (mut app, _events) = crate::app::tests::headless();
        app.files.open_project(PathBuf::from("/p"));
        let entries = ["src/", "a.rs"].map(|name| pepe_core::Entry {
            name: name.trim_end_matches('/').into(),
            dir: name.ends_with('/'),
        });
        app.files.tree.list(Path::new("/p"), entries.into());

        app
    }

    #[test]
    fn made_file_opens_and_takes_the_keys_from_the_tree() {
        let mut app = project();
        app.files.browsing = true;
        app.file_op_done(FileOpResult::Created(
            PathBuf::from("/p/new.rs"),
            false,
            Vec::new(),
        ));
        assert!(!app.files.browsing);
    }

    #[test]
    fn moved_directory_takes_its_tabs_along() {
        let (mut app, _events) = crate::app::tests::with_tab("moved.rs", "fn a() {}\n");
        let path = app.tabs[0].buffer().path().to_owned();
        let old = path.parent().unwrap().to_owned();
        let new = PathBuf::from("/pepe-renamed");
        app.file_ops.stamps.insert(path.clone(), (None, 7));
        app.lang.text_facts_entry(path.clone());
        app.file_op_done(FileOpResult::Transferred {
            copy: false,
            pairs: vec![(old, new.clone())],
            failed: Vec::new(),
            undo: Vec::new(),
        });
        let moved = new.join(path.file_name().unwrap());
        assert_eq!(app.tabs[0].buffer().path(), moved);
        assert_eq!(app.file_ops.stamps.get(&moved), Some(&(None, 7)));
        assert!(!app.file_ops.stamps.contains_key(&path));
        assert!(app.lang.text_facts(&path).is_none());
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
        app.file_op_done(FileOpResult::Trashed(dir.to_path_buf(), Vec::new()));
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[0].buffer().path(), other);
    }
}
