//! Маршрутизация к действиям с файлами: создание, переименование, корзина, итоги.

use std::{
    fs,
    fs::OpenOptions,
    io,
    path::{Path, PathBuf},
};

use pepe_core::{Buffer, Command, Editor};

use crate::{
    app::{App, Event, FileEvent},
    config::{msg::ConfigMsg, settings},
    editor::texts::msg::{How, TextsMsg},
    files::{
        disk::save::Stamp,
        file_moves::{CollisionPolicy, Job, Transfer},
        file_ops::{
            FileOpResult,
            naming::{name, refusal, stem},
        },
        file_undo::{Step, about, mark},
    },
    infra::{util, util::moved},
    search::prompt::{Line, msg::PromptKind},
    text::{Phrase, Text, t},
    vcs::Git,
};

impl App {
    /// Окно получило фокус: каталоги дерева и открытые файлы сверяются с диском. Так в редактор
    /// попадает сделанное вне его: в терминале или другой программой.
    pub(crate) fn sync(&mut self) {
        if self.parts.files.has_project() {
            let open = self
                .parts
                .files
                .tree()
                .nodes()
                .iter()
                .filter(|node| node.open);
            let dirs = std::iter::once(self.parts.files.tree().root().to_owned())
                .chain(open.map(|node| node.path.clone()))
                .collect();
            self.within(
                |parts| &mut parts.files,
                |files, fx| files.list_all(dirs, fx),
            );
        }
        let tabs: Vec<usize> = (0..self.parts.panes.len()).collect();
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
        let Some(index) = self.parts.panes.index_of(buffer.path()) else {
            return;
        };
        let editor = &self.parts.texts[&self.parts.panes[index]];
        let kept = editor.state() != state || editor.is_dirty();
        if kept && !force {
            return;
        }
        let path = buffer.path().to_owned();
        self.within(
            |parts| &mut parts.disk,
            |disk, fx| disk.forget_disk(&path, fx),
        );
        // Отметка диска меняется вместе с текстом: вкладка, не принявшая новый текст, при
        // сохранении предупредит, что файл изменён.
        self.parts.disk.set_stamp(buffer.path(), stamp);
        // Тот же текст (`touch`, форматтер без перемен) история отмены и свёртки переживают.
        if self.parts.texts[&self.parts.panes[index]]
            .buffer()
            .same_text(&buffer)
        {
            return;
        }
        // Вкладка остаётся с прежним текстом, а отметка новая: файл не перечитывается на каждое
        // событие диска.
        if !buffer.is_supported() {
            let name = buffer.path().display();

            return self.show_notice(Phrase::NoLongerText(&name).to_string());
        }
        log!("перечитан с диска {}", buffer.path().display());
        let path = [buffer.path().to_owned()];
        self.parts
            .texts
            .apply(self.parts.panes.get(index), Command::Reload(buffer));
        self.within(
            |parts| &mut parts.texts,
            |texts, fx| texts.announce(&path, fx),
        );
        self.ask_blame(index);
        if settings::path().as_deref()
            == Some(self.parts.texts[&self.parts.panes[index]].buffer().path())
        {
            let text = self.parts.texts[&self.parts.panes[index]]
                .buffer()
                .snapshot()
                .text();
            self.send(ConfigMsg::OnDisk(text));
        }
        if index == self.parts.panes.active() {
            // Вхождения поиска относились к прежнему тексту.
            if self.parts.prompt.asking(&[PromptKind::Find]) {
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
            .parts
            .files
            .tree()
            .selected()
            .and_then(|row| self.parts.files.tree().nodes().get(row));
        let Some((path, name, dir)) =
            node.map(|node| (node.path.clone(), node.name().into_owned(), node.dir))
        else {
            return;
        };
        let dirty = self
            .parts
            .texts
            .iter()
            .any(|editor| editor.is_dirty() && editor.buffer().path().starts_with(&path));
        if dirty {
            return self.show_notice(Phrase::UnsavedIn(&name).to_string());
        }
        let question = crate::chrome::modal::trash(&path, dir);
        let ask = crate::chrome::modal::Ask::Trash(path);
        let focus = crate::paint::Focus::Button(crate::chrome::modal::GO);
        self.within(
            |parts| &mut parts.popup,
            |popup, fx| popup.ask(question, focus, ask, fx),
        );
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
    pub(crate) fn reread_parent_dir(&mut self, path: &Path) {
        let root = self.parts.files.tree().root();
        let shown = |dir: &Path| {
            dir == root
                || (self.parts.files.tree().nodes().iter())
                    .any(|node| node.open && node.path == dir)
        };
        let nearest = (path.ancestors().skip(1))
            .take_while(|dir| dir.starts_with(root))
            .find(|dir| shown(dir));
        if let Some(dir) = nearest.map(Path::to_owned) {
            self.within(
                |parts| &mut parts.files,
                |files, fx| files.list_all(vec![dir], fx),
            );
        }
    }

    /// Работа с диском завершена: дерево и вкладки приводятся к новому состоянию диска.
    pub(crate) fn file_op_done(&mut self, filed: FileOpResult) {
        match filed {
            FileOpResult::Created(path, dir, undo) => self.created(path, dir, undo),
            FileOpResult::DestinationsChecked(transfer) => self.proceed(transfer),
            FileOpResult::Transferred {
                copy,
                pairs,
                failed,
                undo,
            } => self.transferred(copy, pairs, failed, undo),
            FileOpResult::Undone(ran) => self.undone(ran),
            FileOpResult::Trashed(path, undo) => self.trashed(path, undo),
        }
        self.redraw();
    }

    /// Создан файл или папка (`dir`) `path`: она выбрана в дереве, файл открыт.
    fn created(&mut self, path: PathBuf, dir: bool, undo: Vec<Step>) {
        log!("создан {}", path.display());
        let what = Phrase::Act {
            act: Text::ActCreating,
            name: &util::name(&path),
        }
        .to_string();
        self.parts.file_ops.record(what, undo);
        self.close_name();
        self.reread_parent_dir(&path);
        self.parts.files.choose(path.clone());
        if !dir {
            let how = How::jump(self.records(), false);
            self.send(TextsMsg::Open {
                path,
                at: None,
                how,
            });
        }
    }

    /// Пути `pairs` скопированы (`copy`) или перенесены; `failed` - отказы.
    fn transferred(
        &mut self,
        copy: bool,
        pairs: Vec<(PathBuf, PathBuf)>,
        failed: Vec<String>,
        undo: Vec<Step>,
    ) {
        let what = match (copy, &pairs[..]) {
            (true, _) => about(Text::ActCopying, &pairs),
            (false, [(old, new)]) if old.parent() == new.parent() => {
                about(Text::ActRenaming, &pairs)
            }
            (false, _) => about(Text::ActMoving, &pairs),
        };
        self.parts.file_ops.record(what, undo);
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
        if !pairs.is_empty() && self.parts.prompt.asking(&[PromptKind::File]) {
            self.index();
        }
        (self.parts.files).choose_all(pairs.into_iter().map(|(_, new)| new).collect());
        match failed.is_empty() {
            true => self.close_name(),
            false => self.refused(failed.join("; ")),
        }
    }

    /// Путь `path` убран в корзину: вкладки файлов под ним без правок закрываются.
    fn trashed(&mut self, path: PathBuf, undo: Vec<Step>) {
        log!("убран в корзину {}", path.display());
        let what = Phrase::Act {
            act: Text::ActDeleting,
            name: &util::name(&path),
        }
        .to_string();
        self.parts.file_ops.record(what, undo);
        // Вкладка, в которой за время удаления появились правки, остаётся: её текст больше
        // нигде не лежит.
        let gone =
            |editor: &Editor| !editor.is_dirty() && editor.buffer().path().starts_with(&path);
        let doomed: Vec<PathBuf> = (self
            .parts
            .texts
            .ordered(self.parts.panes.tabs())
            .into_iter())
        .filter(|editor| gone(editor))
        .map(|editor| editor.buffer().path().to_owned())
        .collect();
        if !doomed.is_empty() {
            self.send(TextsMsg::Drop(doomed));
        }
        self.reread_parent_dir(&path);
    }

    /// Путь `old` переехал в `new` (перенос, переименование): вкладки файлов под ним едут за
    /// путём с правками, история переходов, слежка и раскрытые папки - тоже.
    pub(crate) fn follow_move(&mut self, old: &Path, new: &Path) {
        self.parts.history.moved(old, new);
        self.parts.session.places_moved(old, new);
        (self.parts.files).moved(old, new, |path| moved(path, old, new));
        // Найденное в панели ведёт к новому пути.
        self.parts.prompt.hits_moved(|path| moved(path, old, new));
        for index in 0..self.parts.panes.len() {
            let path = self.parts.panes[index].to_owned();
            let Some(moved) = moved(&path, old, new) else {
                continue;
            };
            // Вид и отметка диска переезжают на новый путь, остальное о прежнем
            // забывается и для нового считается заново.
            self.parts.viewers.moved(&path, moved.clone());
            self.parts.disk.move_stamp(&path, moved.clone());
            self.parts.lsp.close_file(&path);
            self.parts.diag.problems_closed(&path);
            self.rest();
            self.parts.parse.forget_file(&path);
            self.parts.diag.forget_file(&path);
            self.parts.hints.forget_file(&path);
            self.parts.nav.forget_file(&path);
            self.parts.review.forget_lines(&path);
            self.parts.viewers.forget(&path);
            self.parts.disk.forget(&path);
            // Замечания проверок прежнего пути снимаются: новый путь проверяется
            // заново по `Edited` нового пути.
            self.parts.diag.forget_checked_file(&path);
            self.remap_problems(&path);
            let to = moved.clone();
            let retarget = |texts: &mut crate::editor::Texts, fx: &mut _| {
                texts.retarget(&path, to, fx);
            };
            self.within(|parts| &mut parts.texts, retarget);
            self.within(
                |parts| &mut parts.panes,
                |panes, fx| panes.retarget(index, moved, fx),
            );
            self.ask_blame(index);
            self.ask_diff(index);
        }
    }

    /// Файлы записаны: вкладки записанных помечаются сохранёнными; возвращает отказ записи.
    pub(crate) fn saved(
        &mut self,
        saved: Vec<(PathBuf, Result<u64, crate::files::disk::save::SaveError>)>,
    ) -> Option<String> {
        let (written, asked, failure) = crate::chrome::status::tally(saved);
        // Файл изменён на диске вне редактора: вопрос, брать ли его текст или писать поверх;
        // знака нет в кодировке файла: вопрос, сохранить ли в UTF-8.
        for (path, refused) in asked {
            match refused {
                crate::files::disk::save::SaveError::Unencodable(sign) => {
                    self.unencodable(path, sign)
                }
                _ => {
                    let changed = crate::files::disk::changes::DiskChange::Changed;
                    let asked = |disk: &mut crate::files::disk::Disk, fx: &mut _| {
                        disk.disk_changed(path, changed, fx);
                    };
                    self.within(|parts| &mut parts.disk, asked);
                }
            }
        }
        let mut clean = Vec::new();
        for (path, state) in written {
            // Вкладку закрыли, пока файл писался.
            let Some(index) = self.parts.panes.index_of(&path) else {
                continue;
            };
            self.parts
                .texts
                .apply(self.parts.panes.get(index), Command::Saved(state));
            log!("записан {}", path.display());
            // Записанный текст и есть файл на диске: вопрос о нём снят.
            self.within(
                |parts| &mut parts.disk,
                |disk, fx| disk.forget_disk(&path, fx),
            );
            let checks = &self.parts.config.settings().checks;
            (self.parts.diag).check_soon(checks, &path, std::time::Instant::now());
            // Ответы git о записанном файле и о проекте устарели, не дожидаясь слежки за диском.
            self.parts.review.stale(Some(std::slice::from_ref(&path)));
            self.git(Git::StatusSoon);
            self.ask_blame(index);
            // Правка, набранная за время записи, на диск не попала: настройки применит её
            // сохранение.
            let written = !self.parts.texts[&self.parts.panes[index]].is_dirty();
            if written && settings::path().as_deref() == Some(&path) {
                let text = self.parts.texts[&self.parts.panes[index]]
                    .buffer()
                    .snapshot()
                    .text();
                self.send(ConfigMsg::OnDisk(text));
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

impl App {
    /// Новый файл или папка (`folder`): поле имени в строке дерева под выбранным каталогом
    /// (каталогом выбранного файла, корнем); свёрнутый каталог раскрывается.
    pub(crate) fn ask_create(&mut self, folder: bool) {
        if !self.parts.files.has_project() {
            return;
        }
        self.dismiss();
        let base = self.parts.files.base();
        let row = self
            .parts
            .files
            .tree()
            .nodes()
            .iter()
            .position(|node| node.path == base);
        match row {
            Some(row) => {
                if !self.parts.files.tree().nodes()[row].open
                    && let Some(dir) = self.parts.files.fold(row)
                {
                    self.send(crate::files::msg::FilesMsg::List { dir, quiet: false });
                }
                self.parts.files.select(row);
                // Под каталогом - строки поля и ошибки.
                let page = self.tree_page();
                self.parts.files.reveal(page - 2.0, 0.0);
            }
            None => {
                let (top, page) = (self.parts.files.tree().top(), self.tree_page());
                self.parts.files.scroll_rows(-top, page);
            }
        }
        self.parts.file_ops.name_in(base, folder);
        self.hide_listing();
        self.open_prompt(Line::new(PromptKind::Create, String::new()));
        self.redraw();
    }

    /// Shift+F6 в панели файлов: поле нового имени в строке выбранного, имя без расширения
    /// выделено.
    pub(crate) fn ask_rename(&mut self) {
        let node = self
            .parts
            .files
            .tree()
            .selected()
            .and_then(|row| self.parts.files.tree().nodes().get(row));
        let Some((path, name, dir)) =
            node.map(|node| (node.path.clone(), node.name().into_owned(), node.dir))
        else {
            return;
        };
        self.dismiss();
        self.parts.file_ops.name_in(path, false);
        let mut prompt = Line::new(PromptKind::Rename, name);
        prompt.field.anchor = Some(0);
        prompt.field.caret = stem(&prompt.field.text, dir);
        self.open_prompt(prompt);
        self.redraw();
    }

    /// Enter в поле имени: создаёт файл или папку в фоне; имя с косой чертой в конце - папка,
    /// косая черта внутри - вложенные папки. Занятое имя и негодное - ошибкой под полем.
    pub(crate) fn create(&mut self) {
        let Some(typed) = self
            .parts
            .prompt
            .line()
            .map(|prompt| prompt.field.text.clone())
        else {
            return;
        };
        let Some(name) = name(&typed, true) else {
            return self.refuse(&typed);
        };
        let (target, folder) = self.parts.file_ops.naming();
        let (path, dir) = (target.join(name), folder || typed.ends_with('/'));
        if self.parts.files.in_tree(&path) {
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
                FileOpResult::Created(path.clone(), dir, vec![Step::Trash { path: top, mark }])
            })
            .map_err(|error| refusal(&path, &error))
        });
    }

    /// Enter в поле нового имени: переименование - перенос в ту же папку под новым именем.
    pub(crate) fn rename(&mut self) {
        let Some(typed) = self
            .parts
            .prompt
            .line()
            .map(|prompt| prompt.field.text.clone())
        else {
            return;
        };
        let Some(name) = name(&typed, false) else {
            return self.refuse(&typed);
        };
        let old = self.parts.file_ops.naming().0.to_owned();
        let new = old.with_file_name(name);
        if new == old {
            return self.dismiss();
        }
        if self.parts.files.in_tree(&new) {
            return self.refuse_taken(&new);
        }
        let jobs = vec![Job {
            from: old,
            to: new,
            take: CollisionPolicy::Free,
        }];
        self.relocate(Transfer { copy: false, jobs });
    }

    /// Сделанное полем имени готово: поле закрывается, если оно ещё открыто.
    pub(crate) fn close_name(&mut self) {
        if self
            .parts
            .prompt
            .asking(&[PromptKind::Create, PromptKind::Rename])
        {
            self.dismiss();
        }
    }

    /// Негодное имя `typed`: ошибка под полем.
    pub(crate) fn refuse(&mut self, typed: &str) {
        self.parts.file_ops.name_error(Some(match typed.is_empty() {
            true => t(Text::NeedName).into(),
            false => Phrase::BadName(&typed).to_string(),
        }));
        self.redraw();
    }

    pub(crate) fn refuse_taken(&mut self, path: &Path) {
        let error = io::Error::from(io::ErrorKind::AlreadyExists);
        self.parts.file_ops.name_error(Some(refusal(path, &error)));
        self.redraw();
    }

    /// Отказ создать или переименовать: под полем имени, если оно ещё открыто, иначе - в
    /// строке статуса.
    pub(crate) fn refused(&mut self, error: String) {
        if !self
            .parts
            .prompt
            .asking(&[PromptKind::Create, PromptKind::Rename])
        {
            return self.fail(error);
        }
        self.parts.file_ops.name_error(Some(error));
        self.redraw();
    }
}
