//! Изменения на диске: дерево и вкладки следуют за ними, а вкладке, файл которой изменили
//! или удалили при несохранённых правках, редактор задаёт вопрос окошком.

use crate::app::FileEvent;
use crate::files::Files;
use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use pepe_core::{Buffer, Encoding};
use winit::{event_loop::ActiveEventLoop, keyboard::Key};

use crate::text::{Phrase, Text, t};
use crate::{
    app::{App, Event},
    chrome::modal::ModalAction,
    viewers::ViewKind,
};
use crate::{
    files::save::{self, Stamp, stamp},
    paint::{Focus, Role},
    platform::Change,
};

/// Что случилось на диске с файлом вкладки, пока редактор о нём не спросил.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DiskChange {
    /// Изменён, а во вкладке несохранённые правки.
    Changed,
    Deleted,
}

/// Итог сверки файла вкладки с диском.
pub enum DiskCheck {
    Gone,
    /// Изменён: что вышло с новым текстом и отметка диска.
    Changed(ReloadedText, Option<Stamp>),
}

/// Новый текст изменённого файла.
pub enum ReloadedText {
    Text(Buffer),
    /// Не читался: во вкладке были правки.
    Skipped,
    /// Не прочитался: текст ошибки.
    Failed(String),
}

/// Сверка файла `path` с отметкой `known`: `None` - не изменился или есть, но не читается
/// (остаётся в редакторе как был). Текст читается в кодировке вкладки `encoding`, только если
/// во вкладке нет правок; вид картинки, PDF и архива читает уже окно.
fn check_against_disk(
    path: &Path,
    known: Option<Stamp>,
    (dirty, encoding): (bool, Encoding),
) -> Option<DiskCheck> {
    let now = stamp(path);

    Some(match now {
        // Ошибка, кроме "нет файла" (нет прав на каталог, петля ссылок), - файл есть.
        None if path.try_exists().is_ok_and(|exists| !exists) => DiskCheck::Gone,
        None => return None,
        Some(_) if now == known => return None,
        Some(_) if dirty || !ViewKind::of(path).edits_text() => {
            DiskCheck::Changed(ReloadedText::Skipped, now)
        }
        Some(_) => match ViewKind::read(path, Some(encoding)) {
            Ok(buffer) => DiskCheck::Changed(ReloadedText::Text(buffer), now),
            Err(error) => DiskCheck::Changed(ReloadedText::Failed(error.to_string()), now),
        },
    })
}

/// Что делать с изменённым на диске файлом вкладки.
#[derive(Debug, PartialEq)]
enum Action {
    /// Подставить новый текст.
    Reload,
    /// Спросить: во вкладке правки.
    Ask,
    /// Сверить заново: текст не читался из-за правок, а их уже нет.
    Recheck,
    /// Сказать, что файл не прочитался, и запомнить отметку: без повторных сверок.
    Fail,
}

/// Решение по итогу чтения `read` и тому, есть ли во вкладке правки сейчас.
fn action(read: &ReloadedText, dirty: bool) -> Action {
    match (read, dirty) {
        (_, true) => Action::Ask,
        (ReloadedText::Text(_), false) => Action::Reload,
        (ReloadedText::Skipped, false) => Action::Recheck,
        (ReloadedText::Failed(_), false) => Action::Fail,
    }
}

/// Окошко вопроса о файле: заголовок, пояснение и кнопки.
pub(crate) struct Question {
    pub(crate) title: &'static str,
    /// Имя файла вкладки: пояснение идёт после него.
    pub(crate) name: String,
    pub(crate) text: &'static str,
    pub(crate) buttons: &'static [(&'static str, Role)],
}

impl Question {
    /// Кнопка, выбранная клавишами: `chosen` либо основная.
    fn focus(&self, chosen: Option<usize>) -> usize {
        let primary = self
            .buttons
            .iter()
            .position(|(_, role)| *role == Role::Primary);

        chosen.or(primary).unwrap_or(0).min(self.buttons.len() - 1)
    }

    /// Окошко для отрисовки с выбранной кнопкой `chosen`.
    pub(crate) fn view(self, chosen: Option<usize>) -> crate::chrome::modal::View {
        let focus = Focus::Button(self.focus(chosen));

        crate::chrome::modal::View {
            width: 540.0,
            warning: true,
            title: self.title.into(),
            close: false,
            name: self.name,
            text: self.text,
            checks: Vec::new(),
            buttons: (self.buttons.iter())
                .map(|(label, role)| ((*label).into(), *role))
                .collect(),
            focus,
        }
    }
}

/// Сколько после начала записи файла его события диска считаются своими.
pub(crate) const OWN: Duration = Duration::from_secs(2);

/// Пачка событий диска, разобранная для редактора.
#[derive(Debug, Default, PartialEq)]
struct DiskEventBatch {
    /// Пути без временных файлов записи и копий проверок: их вкладки сверяются с диском.
    tabs: Vec<PathBuf>,
    /// Из них изменённые не своей записью: для поиска, проверок и дерева.
    foreign: Vec<PathBuf>,
    /// Из чужих - те, что появились, пропали или переименованы: их каталоги перечитываются.
    moved: Vec<PathBuf>,
    /// Область изменённых файлов могла смениться: файл появился или пропал, изменился git.
    scope: bool,
}

/// Разбирает пачку событий диска; `own` - путь пишет сам редактор.
fn sort_out(changes: Vec<Change>, own: impl Fn(&Path) -> bool) -> DiskEventBatch {
    let mut sorted = DiskEventBatch::default();
    for Change { path, presence } in changes {
        let transient = path.file_name().is_some_and(|name| {
            save::is_temporary(name)
                || name
                    .as_encoded_bytes()
                    .starts_with(crate::lang::checks::COPY.as_bytes())
        });
        if transient {
            continue;
        }
        sorted.tabs.push(path.clone());
        if own(&path) {
            continue;
        }
        let git = path.components().any(|part| part.as_os_str() == ".git");
        sorted.scope |= presence || git;
        if presence {
            sorted.moved.push(path.clone());
        }
        sorted.foreign.push(path);
    }

    sorted
}

impl App {
    /// Изменения на диске `sorted`: ответы о записанных файлах устаревают у git, о записанных
    /// не редактором - и у языковых серверов (своя запись им уже известна). Потерянные события
    /// и изменения в самом git делают устаревшим всё.
    fn invalidate(&mut self, sorted: &DiskEventBatch, lost: bool) {
        let git = |path: &PathBuf| path.components().any(|part| part.as_os_str() == ".git");
        if lost || sorted.foreign.iter().any(git) {
            return self.outdate_all();
        }
        self.review.stale(Some(&sorted.tabs));
        if sorted.scope {
            self.review.stale(None);
        }
        self.lsp.stale(Some(&sorted.foreign));
    }

    /// Устаревают все ответы на долгие вопросы: ветка сменилась, события диска потеряны.
    pub(crate) fn outdate_all(&mut self) {
        self.review.stale(None);
        self.lsp.stale(None);
        self.find.mark_stale();
    }

    /// Снимает подписки на каталоги `dirs`, которые не показаны в дереве и не содержат файлов
    /// открытых вкладок.
    pub(crate) fn unwatch(&mut self, dirs: &[PathBuf]) {
        let Some(watcher) = &mut self.files.watcher else {
            return;
        };
        let shown = |dir: &Path| {
            dir == self.files.tree.root()
                || *dir == self.files.tree.root().join(".git")
                || (self.files.tree.nodes().iter()).any(|node| node.open && node.path == dir)
                || (self.tabs.iter()).any(|editor| editor.buffer().path().parent() == Some(dir))
        };
        for dir in dirs.iter().filter(|dir| !shown(dir)) {
            watcher.unwatch(dir);
        }
    }

    /// Ядро сообщило об изменениях путей `changes`; `lost` - часть событий потеряна, и всё
    /// сверяется заново.
    pub(crate) fn disk_changed(&mut self, changes: Vec<Change>, lost: bool) {
        let now = Instant::now();
        let writing = &mut self.file_ops.writing;
        writing.retain(|_, &mut at| now.duration_since(at) < OWN);
        let mut sorted = sort_out(changes, |path| writing.contains_key(path));
        sorted.scope |= lost;
        let declared: Vec<PathBuf> = match lost {
            true => self.lang.declared_files(),
            false => sorted.tabs.clone(),
        };
        self.forget_hierarchy(declared.iter().map(PathBuf::as_path));
        self.invalidate(&sorted, lost);
        self.git(crate::vcs::Git::StatusSoon);
        if !lost {
            // Своя запись могла попасть под чужую правку (форматтер на сохранение): вкладки
            // сверяются по отметке диска всегда.
            let tabs: Vec<usize> = (sorted.tabs.iter())
                .filter_map(|path| self.tabs.index_of(path))
                .collect();
            self.recheck_all(&tabs);
        }
        if sorted.foreign.is_empty() && !lost {
            return;
        }
        // Найденное поиском по проекту и его предпросмотр могли устареть.
        self.find.mark_stale();
        // Свои проверки: изменившиеся файлы, а при появлении, пропаже файла или смене индекса
        // git в области изменённых файлов - вся область.
        if !self.chrome.settings().checks.is_empty() {
            if sorted.scope && !self.chrome.settings().whole_project {
                self.check_scope();
            } else {
                // Удалённые файлы отсеет рабочий поток проверок: диск - не в UI-потоке.
                let targets: Vec<_> = (sorted.foreign.iter())
                    .filter(|path| self.tabs.index_of(path).is_none())
                    .map(|path| crate::lang::checks::Target {
                        path: path.clone(),
                        text: None,
                    })
                    .collect();
                if !targets.is_empty() {
                    self.run_checks(targets, false);
                }
            }
        }
        if lost {
            return self.sync();
        }
        // Показанные каталоги дерева: корень и раскрытые. Перечитывается показанный каталог,
        // в котором путь появился или пропал.
        let shown: HashSet<&Path> = std::iter::once(self.files.tree.root())
            .chain(
                (self.files.tree.nodes().iter())
                    .filter(|node| node.open)
                    .map(|node| node.path.as_path()),
            )
            .collect();
        let dirs: BTreeSet<PathBuf> = (sorted.moved.iter())
            .filter_map(|path| path.parent())
            .filter(|dir| shown.contains(dir))
            .map(Path::to_owned)
            .collect();
        self.list_all(dirs.into_iter().collect());
    }

    /// Сверяет файл вкладки `index` с диском в фоновом потоке; итог приходит событием
    /// `Rechecked`. Новый текст читается, только если во вкладке нет правок.
    pub(crate) fn recheck(&self, index: usize) {
        self.recheck_all(&[index]);
    }

    /// Сверяет файлы вкладок `indexes` с диском одним фоновым потоком.
    pub(crate) fn recheck_all(&self, indexes: &[usize]) {
        let asked: Vec<_> = (indexes.iter())
            .map(|&index| &self.tabs[index])
            // Стенограмму работающего чата ведёт сам чат: её вкладка полнее файла на диске.
            // Файл не в UTF-8 не перечитывается; картинка, PDF и архив сверяются.
            .filter(|editor| {
                let path = editor.buffer().path();
                (editor.buffer().is_supported() || !ViewKind::of(path).edits_text())
                    && !self.talk.has_chat(path)
            })
            .map(|editor| {
                let path = editor.buffer().path().to_owned();
                let known = self.file_ops.stamps.get(&path).copied();

                let tab = (editor.is_dirty(), editor.buffer().encoding());

                (path, known, editor.state(), tab)
            })
            .collect();
        if asked.is_empty() {
            return;
        }
        let proxy = self.proxy.clone();
        crate::infra::guard::spawn("сверка с диском", move || {
            for (path, known, state, tab) in asked {
                let Some(outcome) = check_against_disk(&path, known, tab) else {
                    continue;
                };
                // Ошибка отправки означает, что цикл событий уже завершён.
                if proxy
                    .send_event(Event::File(FileEvent::Rechecked(path, state, outcome)))
                    .is_err()
                {
                    return;
                }
            }
        });
    }

    /// Итог сверки файла `path`, который был во вкладке в состоянии текста `state`.
    pub(crate) fn rechecked(&mut self, path: PathBuf, state: u64, outcome: DiskCheck) {
        let Some(index) = self.tabs.index_of(&path) else {
            return;
        };
        let dirty = self.tabs[index].is_dirty();
        let (read, stamp) = match outcome {
            DiskCheck::Gone => {
                self.file_ops.disk.insert(path, DiskChange::Deleted);
                return self.redraw();
            }
            DiskCheck::Changed(..) if !ViewKind::of(&path).edits_text() => {
                return self.reread_view(path);
            }
            DiskCheck::Changed(read, stamp) => (read, stamp),
        };
        match (action(&read, dirty), read) {
            (Action::Reload, ReloadedText::Text(buffer)) => {
                self.reloaded(buffer, state, stamp, false)
            }
            (Action::Ask, _) => {
                self.file_ops.disk.insert(path, DiskChange::Changed);
            }
            (Action::Recheck, _) => self.recheck(index),
            (Action::Fail, ReloadedText::Failed(error)) => {
                // Отметка запомнена: следующая сверка не прочитает файл снова, пока он не
                // изменится.
                if let Some(stamp) = stamp {
                    self.file_ops.stamps.insert(path.clone(), stamp);
                }
                self.fail(
                    Phrase::NotRead {
                        path: &path.display(),
                        error: &error,
                    }
                    .to_string(),
                );
            }
            _ => {}
        }
        self.redraw();
    }

    /// Вопрос о файле показанной вкладки, если на диске с ним что-то случилось.
    pub(crate) fn question(&self) -> Option<Question> {
        let editor = self.tabs.shown()?;
        let disk = self.file_ops.disk.get(editor.buffer().path())?;

        let name = editor
            .buffer()
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());

        Some(ask(*disk, editor.is_dirty(), name.unwrap_or_default()))
    }

    /// Клавиша при открытом вопросе: стрелки и Tab выбирают кнопку, Enter нажимает её.
    pub(crate) fn question_key(&mut self, key: &Key, event_loop: &ActiveEventLoop) {
        let Some(question) = self.question() else {
            return;
        };
        let focus = Focus::Button(question.focus(self.file_ops.answer_at));
        let shift = self.mouse.modifiers().shift_key();
        let shape = (0, question.buttons.len(), None);
        match crate::chrome::modal::key(focus, key, shift, shape) {
            ModalAction::Moved(Focus::Button(button)) => self.file_ops.answer_at = Some(button),
            ModalAction::Press(button) => return self.answer(button, event_loop),
            _ => return,
        }
        self.redraw();
    }

    /// Нажата кнопка `button` вопроса о файле показанной вкладки.
    pub(crate) fn answer(&mut self, button: usize, event_loop: &ActiveEventLoop) {
        let Some(editor) = self.tabs.get(self.tabs.active()) else {
            return;
        };
        let path = editor.buffer().path().to_owned();
        let (Some(disk), dirty) = (self.file_ops.disk.get(&path).copied(), editor.is_dirty())
        else {
            return;
        };
        self.file_ops.answer_at = None;
        match reply(disk, dirty, button) {
            Reply::Reload => {
                let (state, proxy) = (editor.state(), self.proxy.clone());
                let encoding = editor.buffer().encoding();
                proxy.spawn(move || {
                    let read = ViewKind::read(&path, Some(encoding))
                        .map_err(|error| format!("{}: {error}", path.display()));
                    Event::File(FileEvent::Restored(read, state, stamp(&path)))
                });
            }
            Reply::Overwrite => {
                self.file_ops.disk.remove(&path);
                // Без отметки диска запись не сверяет файл с прочитанным: пишет поверх.
                self.file_ops.stamps.remove(&path);
                let next = self.guard.save(Some(vec![path]));
                self.follow(next, event_loop);
            }
            Reply::Close => self.drop_tabs(&[path]),
        }
        self.redraw();
    }
}

/// Вопрос о файле, с которым на диске случилось `disk`; `dirty` - есть несохранённые правки.
fn ask(disk: DiskChange, dirty: bool, name: String) -> Question {
    match (disk, dirty) {
        (DiskChange::Changed, dirty) => Question {
            title: t(Text::FileChangedOnDisk),
            name,
            text: if dirty {
                t(Text::ChangedWithEdits)
            } else {
                t(Text::ChangedNoEdits)
            },
            buttons: const {
                &[
                    (t(Text::WriteMine), Role::Quiet),
                    (t(Text::TakeFromDisk), Role::Primary),
                ]
            },
        },
        (DiskChange::Deleted, true) => Question {
            title: t(Text::FileDeletedFromDisk),
            name,
            text: t(Text::DeletedWithEdits),
            buttons: const {
                &[
                    (t(Text::SaveAgain), Role::Quiet),
                    (t(Text::CloseTab), Role::Primary),
                ]
            },
        },
        (DiskChange::Deleted, false) => Question {
            title: t(Text::FileDeletedFromDisk),
            name,
            text: t(Text::DeletedTabCloses),
            buttons: const { &[(t(Text::CloseTab), Role::Primary)] },
        },
    }
}

/// Что делает кнопка вопроса.
#[derive(Debug, PartialEq)]
enum Reply {
    /// Загрузить с диска: правки стираются.
    Reload,
    /// Записать свой текст поверх изменённого или удалённого файла.
    Overwrite,
    /// Закрыть вкладку удалённого файла: правки стираются.
    Close,
}

/// Кнопка `button` вопроса `ask(disk, dirty)`.
fn reply(disk: DiskChange, dirty: bool, button: usize) -> Reply {
    match (disk, dirty, button) {
        (DiskChange::Changed, _, 0) | (DiskChange::Deleted, true, 0) => Reply::Overwrite,
        (DiskChange::Changed, ..) => Reply::Reload,
        (DiskChange::Deleted, ..) => Reply::Close,
    }
}

impl Files {
    /// Подписывается на изменения каталога `dir`.
    pub(crate) fn watch(&mut self, dir: &Path) {
        if let Some(watcher) = &mut self.watcher {
            watcher.watch(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::app::ViewEvent;

    #[test]
    fn unreadable_file_is_not_gone() {
        let directory = crate::infra::util::TempDir::new("locked");
        let path = directory.join("файл.txt");
        fs::write(&path, "текст").unwrap();
        let known = stamp(&path);
        crate::platform::set_mode(&directory, 0o000).unwrap();
        // Суперпользователь читает и закрытый каталог: тогда проверять нечего.
        let locked = fs::metadata(&path).is_err();
        let unreadable = check_against_disk(&path, known, (false, Encoding::UTF8));
        crate::platform::set_mode(&directory, 0o755).unwrap();
        fs::remove_file(&path).unwrap();
        let gone = check_against_disk(&path, known, (false, Encoding::UTF8));

        assert!(!locked || unreadable.is_none());
        assert!(matches!(gone, Some(DiskCheck::Gone)));
    }

    #[test]
    fn disk_events_are_sorted_by_who_changed_what() {
        let change = |path: &str, presence| Change {
            path: PathBuf::from(path),
            presence,
        };
        let own = |path: &Path| path == Path::new("/p/saved.php");
        let paths = |paths: &[&str]| paths.iter().map(PathBuf::from).collect::<Vec<_>>();
        // Своя запись: временный файл, переименованный поверх файла.
        let saved = sort_out(
            vec![
                change("/p/.saved.php.7.pepe-save", true),
                change("/p/saved.php", true),
            ],
            own,
        );
        assert_eq!(
            saved,
            DiskEventBatch {
                tabs: paths(&["/p/saved.php"]),
                ..DiskEventBatch::default()
            }
        );
        // Копия для проверки пропускается, чужая правка - без смены области.
        let edited = sort_out(
            vec![
                change("/p/.pepe-check-1-a.php", true),
                change("/p/a.php", false),
            ],
            own,
        );
        assert_eq!(edited.foreign, paths(&["/p/a.php"]));
        assert!(!edited.scope && edited.moved.is_empty());
        // Новый файл и удаление меняют область и каталог; индекс git - область.
        let created = sort_out(vec![change("/p/new.php", true)], own);
        assert_eq!(
            (created.moved, created.scope),
            (paths(&["/p/new.php"]), true)
        );
        let committed = sort_out(vec![change("/p/.git/index", false)], own);
        assert!(committed.scope && committed.moved.is_empty());
    }

    #[test]
    fn every_button_of_a_disk_question_does_what_it_says() {
        let cases = [
            (
                DiskChange::Changed,
                false,
                [Reply::Overwrite, Reply::Reload].as_slice(),
            ),
            (
                DiskChange::Changed,
                true,
                &[Reply::Overwrite, Reply::Reload],
            ),
            (DiskChange::Deleted, true, &[Reply::Overwrite, Reply::Close]),
            (DiskChange::Deleted, false, &[Reply::Close]),
        ];
        for (disk, dirty, replies) in cases {
            let Question { text, buttons, .. } = ask(disk, dirty, "a.php".into());
            assert_eq!(text.contains("несохранённые правки"), dirty);
            assert_eq!(buttons.len(), replies.len());
            for (button, expected) in replies.iter().enumerate() {
                assert_eq!(
                    &reply(disk, dirty, button),
                    expected,
                    "{:?}",
                    buttons[button]
                );
            }
            // Основная кнопка выбрана сразу и стоит последней.
            let question = ask(disk, dirty, "a.php".into());
            assert_eq!(question.focus(None), replies.len() - 1);
            assert_eq!(question.focus(Some(0)), 0);
        }
    }

    #[test]
    fn changed_picture_on_disk_is_read_again() {
        let (mut app, events) = crate::app::tests::headless();
        let dir = crate::infra::util::TempDir::new("redraw");
        let path = dir.join("redraw.png");
        std::fs::write(&path, "не картинка").unwrap();
        app.tabs
            .push(pepe_core::Editor::new(ViewKind::read(&path, None).unwrap()));
        app.recheck(0);
        let rechecked = events.recv_timeout(Duration::from_secs(5)).unwrap();
        let Event::File(FileEvent::Rechecked(checked, state, outcome)) = rechecked else {
            panic!("ждали Rechecked");
        };
        app.rechecked(checked, state, outcome);
        let stamped = events.recv_timeout(Duration::from_secs(5)).unwrap();
        let pictured = events.recv_timeout(Duration::from_secs(5)).unwrap();

        assert!(
            matches!(stamped, Event::File(FileEvent::StampRead(ref at, Some(_))) if *at == path)
        );
        assert!(
            matches!(pictured, Event::View(ViewEvent::PictureDecoded(ref at, Err(_))) if *at == path)
        );
    }

    #[test]
    fn changed_file_is_reloaded_asked_rechecked_or_reported_once() {
        let failed = ReloadedText::Failed("нет доступа".into());
        assert_eq!(action(&failed, false), Action::Fail);
        assert_eq!(action(&failed, true), Action::Ask);
        assert_eq!(action(&ReloadedText::Skipped, false), Action::Recheck);
        assert_eq!(action(&ReloadedText::Skipped, true), Action::Ask);
    }
}
