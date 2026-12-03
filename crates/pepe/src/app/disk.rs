//! Изменения на диске: дерево и вкладки следуют за ними, а вкладке, файл которой изменили
//! или удалили при несохранённых правках, редактор задаёт вопрос окошком.

use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
    thread,
};

use pepe_core::Buffer;
use winit::{
    event_loop::ActiveEventLoop,
    keyboard::{Key, NamedKey},
};

use super::{App, Event, Stamp, files::stamp, project::after_close};

/// Что случилось на диске с файлом вкладки, пока редактор о нём не спросил.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Disk {
    /// Изменён, а во вкладке несохранённые правки.
    Changed,
    Deleted,
}

/// Итог сверки файла вкладки с диском.
pub enum Outcome {
    Gone,
    /// Изменён: что вышло с новым текстом и отметка диска.
    Changed(Read, Option<Stamp>),
}

/// Новый текст изменённого файла.
pub enum Read {
    Text(Buffer),
    /// Не читался: во вкладке были правки.
    Skipped,
    /// Не прочитался: текст ошибки.
    Failed(String),
}

/// Сверка файла `path` с отметкой `known`: `None` - не изменился или есть, но не читается
/// (остаётся в редакторе как был). Текст читается, только если во вкладке нет правок.
fn examine(path: &Path, known: Option<Stamp>, dirty: bool) -> Option<Outcome> {
    let now = stamp(path);

    Some(match now {
        None if path.exists() => return None,
        None => Outcome::Gone,
        Some(_) if now == known => return None,
        Some(_) if dirty => Outcome::Changed(Read::Skipped, now),
        Some(_) => match Buffer::open(path) {
            Ok(buffer) => Outcome::Changed(Read::Text(buffer), now),
            Err(error) => Outcome::Changed(Read::Failed(error.to_string()), now),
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
fn action(read: &Read, dirty: bool) -> Action {
    match (read, dirty) {
        (_, true) => Action::Ask,
        (Read::Text(_), false) => Action::Reload,
        (Read::Skipped, false) => Action::Recheck,
        (Read::Failed(_), false) => Action::Fail,
    }
}

/// Окошко вопроса о файле: заголовок, пояснение и кнопки.
pub(super) struct Question {
    pub(super) title: &'static str,
    pub(super) text: &'static str,
    pub(super) buttons: &'static [&'static str],
}

const UNSAVED: &str = "Во вкладке есть несохранённые правки.";

impl App {
    /// Подписывается на изменения каталога `dir`.
    pub(super) fn watch(&mut self, dir: &std::path::Path) {
        if let Some(watcher) = &mut self.watcher {
            watcher.watch(dir);
        }
    }

    /// Ядро сообщило об изменениях путей `paths`; `lost` - часть событий потеряна, и всё
    /// сверяется заново.
    pub(super) fn disk_changed(&mut self, paths: Vec<PathBuf>, lost: bool) {
        // Копии правленого текста для своих проверок живут миг и к проекту не относятся.
        let copy = |path: &PathBuf| {
            (path.file_name())
                .is_some_and(|name| name.to_string_lossy().starts_with(super::checks::COPY))
        };
        let paths: Vec<PathBuf> = paths.into_iter().filter(|path| !copy(path)).collect();
        if paths.is_empty() && !lost {
            return;
        }
        // Найденное поиском по проекту и его предпросмотр могли устареть.
        self.find.grep.forget();
        // Свои проверки: по всему проекту - только изменившиеся файлы, а по изменённым файлам
        // область могла смениться (файл закоммичен, появился новый).
        if !self.settings.checks.is_empty() {
            match self.settings.whole_project {
                true => {
                    // Удалённые файлы отсеет рабочий поток проверок: диск - не в UI-потоке.
                    let targets = (paths.iter())
                        .filter(|path| self.tab_of(path).is_none())
                        .map(|path| super::checks::Target {
                            path: path.clone(),
                            text: None,
                        });
                    let targets: Vec<_> = targets.collect();
                    if !targets.is_empty() {
                        self.run_checks(targets, false);
                    }
                }
                false => self.check_scope(),
            }
        }
        if lost {
            return self.sync();
        }
        // Показанные каталоги дерева: корень и раскрытые. Перечитывается каталог, где лежит
        // путь, если он показан.
        let shown: HashSet<&Path> = std::iter::once(self.tree.root())
            .chain(
                (self.tree.nodes().iter())
                    .filter(|node| node.open)
                    .map(|node| node.path.as_path()),
            )
            .collect();
        let dirs: BTreeSet<PathBuf> = (paths.iter())
            .filter_map(|path| path.parent())
            .filter(|dir| shown.contains(dir))
            .map(Path::to_owned)
            .collect();
        let tabs: Vec<usize> = paths.iter().filter_map(|path| self.tab_of(path)).collect();
        self.recheck_all(&tabs);
        self.list_all(dirs.into_iter().collect());
    }

    /// Сверяет файл вкладки `index` с диском в фоновом потоке; итог приходит событием
    /// `Rechecked`. Новый текст читается, только если во вкладке нет правок.
    pub(super) fn recheck(&self, index: usize) {
        self.recheck_all(&[index]);
    }

    /// Сверяет файлы вкладок `indexes` с диском одним фоновым потоком.
    pub(super) fn recheck_all(&self, indexes: &[usize]) {
        let asked: Vec<(PathBuf, Option<Stamp>, u64, bool)> = (indexes.iter())
            .map(|&index| &self.tabs[index])
            // Стенограмму работающего чата ведёт сам чат: её вкладка полнее файла на диске.
            .filter(|editor| {
                editor.buffer().is_supported()
                    && !self.talk.chats.contains_key(editor.buffer().path())
            })
            .map(|editor| {
                let path = editor.buffer().path().to_owned();
                let known = self.file_ops.stamps.get(&path).copied();

                (path, known, editor.state(), editor.is_dirty())
            })
            .collect();
        if asked.is_empty() {
            return;
        }
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            for (path, known, state, dirty) in asked {
                let Some(outcome) = examine(&path, known, dirty) else {
                    continue;
                };
                // Ошибка отправки означает, что цикл событий уже завершён.
                if proxy
                    .send_event(Event::Rechecked(path, state, outcome))
                    .is_err()
                {
                    return;
                }
            }
        });
    }

    /// Итог сверки файла `path`, который был во вкладке в состоянии текста `state`.
    pub(super) fn rechecked(&mut self, path: PathBuf, state: u64, outcome: Outcome) {
        let Some(index) = self.tab_of(&path) else {
            return;
        };
        let dirty = self.tabs[index].is_dirty();
        let (read, stamp) = match outcome {
            Outcome::Gone => {
                self.file_ops.disk.insert(path, Disk::Deleted);
                return self.redraw();
            }
            Outcome::Changed(read, stamp) => (read, stamp),
        };
        match (action(&read, dirty), read) {
            (Action::Reload, Read::Text(buffer)) => self.reloaded(buffer, state, stamp, false),
            (Action::Ask, _) => {
                self.file_ops.disk.insert(path, Disk::Changed);
            }
            (Action::Recheck, _) => self.recheck(index),
            (Action::Fail, Read::Failed(error)) => {
                // Отметка запомнена: следующая сверка не прочитает файл снова, пока он не изменится.
                if let Some(stamp) = stamp {
                    self.file_ops.stamps.insert(path.clone(), stamp);
                }
                self.say(format!("{}: не прочитан: {error}", path.display()));
            }
            _ => {}
        }
        self.redraw();
    }

    /// Вопрос о файле показанной вкладки, если на диске с ним что-то случилось.
    pub(super) fn question(&self) -> Option<Question> {
        let editor = self.tabs.get(self.active)?;
        let disk = self.file_ops.disk.get(editor.buffer().path())?;

        Some(ask(*disk, editor.is_dirty()))
    }

    /// Клавиша при открытом вопросе: стрелки и Tab выбирают кнопку, Enter нажимает её.
    pub(super) fn question_key(&mut self, key: &Key, event_loop: &ActiveEventLoop) {
        let Some(question) = self.question() else {
            return;
        };
        let count = question.buttons.len();
        match key {
            Key::Named(NamedKey::ArrowLeft) => {
                self.file_ops.answer_at = (self.file_ops.answer_at + count - 1) % count
            }
            Key::Named(NamedKey::ArrowRight | NamedKey::Tab) => {
                self.file_ops.answer_at = (self.file_ops.answer_at + 1) % count
            }
            Key::Named(NamedKey::Enter) => return self.answer(self.file_ops.answer_at, event_loop),
            _ => return,
        }
        self.redraw();
    }

    /// Нажата кнопка `button` вопроса о файле показанной вкладки.
    pub(super) fn answer(&mut self, button: usize, event_loop: &ActiveEventLoop) {
        let Some(editor) = self.tabs.get(self.active) else {
            return;
        };
        let path = editor.buffer().path().to_owned();
        let (Some(disk), dirty) = (self.file_ops.disk.get(&path).copied(), editor.is_dirty())
        else {
            return;
        };
        self.file_ops.answer_at = 0;
        match reply(disk, dirty, button) {
            Reply::Reload => {
                let (state, proxy) = (editor.state(), self.proxy.clone());
                thread::spawn(move || {
                    let read =
                        Buffer::open(&path).map_err(|error| format!("{}: {error}", path.display()));
                    // Ошибка отправки означает, что цикл событий уже завершён.
                    let _ = proxy.send_event(Event::Restored(read, state, stamp(&path)));
                });
            }
            Reply::Overwrite => {
                self.file_ops.disk.remove(&path);
                // Без отметки диска запись не сверяет файл с прочитанным: пишет поверх.
                self.file_ops.stamps.remove(&path);
                self.file_ops.save_only = Some(path);
                let next = self.guard.save();
                self.follow(next, event_loop);
                self.file_ops.save_only = None;
            }
            Reply::Close => {
                self.file_ops.disk.remove(&path);
                let index = self.active;
                self.forget(index);
                self.active = after_close(self.active, index, self.tabs.len());
                self.settle();
            }
        }
        self.redraw();
    }
}

/// Вопрос о файле, с которым на диске случилось `disk`; `dirty` - есть несохранённые правки.
fn ask(disk: Disk, dirty: bool) -> Question {
    match (disk, dirty) {
        (Disk::Changed, _) => Question {
            title: "Файл изменён на диске",
            text: UNSAVED,
            buttons: &["Загрузить с диска", "Записать мой текст"],
        },
        (Disk::Deleted, true) => Question {
            title: "Файл удалён на диске",
            text: UNSAVED,
            buttons: &["Закрыть вкладку", "Сохранить мой текст"],
        },
        (Disk::Deleted, false) => Question {
            title: "Файл удалён на диске",
            text: "Вкладка закроется.",
            buttons: &["ОК"],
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
fn reply(disk: Disk, dirty: bool, button: usize) -> Reply {
    match (disk, dirty, button) {
        (Disk::Changed, _, 0) => Reply::Reload,
        (Disk::Changed, ..) | (Disk::Deleted, true, 1) => Reply::Overwrite,
        (Disk::Deleted, ..) => Reply::Close,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_of_a_disk_question_does_what_it_says() {
        let cases = [
            (
                Disk::Changed,
                false,
                [Reply::Reload, Reply::Overwrite].as_slice(),
            ),
            (Disk::Changed, true, &[Reply::Reload, Reply::Overwrite]),
            (Disk::Deleted, true, &[Reply::Close, Reply::Overwrite]),
            (Disk::Deleted, false, &[Reply::Close]),
        ];
        for (disk, dirty, replies) in cases {
            let buttons = ask(disk, dirty).buttons;
            assert_eq!(buttons.len(), replies.len());
            for (button, expected) in replies.iter().enumerate() {
                assert_eq!(
                    &reply(disk, dirty, button),
                    expected,
                    "{:?}",
                    buttons[button]
                );
            }
        }
    }

    #[test]
    fn changed_file_is_reloaded_asked_rechecked_or_reported_once() {
        let failed = Read::Failed("нет доступа".into());
        assert_eq!(action(&failed, false), Action::Fail);
        assert_eq!(action(&failed, true), Action::Ask);
        assert_eq!(action(&Read::Skipped, false), Action::Recheck);
        assert_eq!(action(&Read::Skipped, true), Action::Ask);
    }
}
