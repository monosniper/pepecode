//! Маршрутизация к переменам на диске, вопросу о файле, закрытию окна и перечитыванию в
//! кодировке.

use std::{path::PathBuf, time::Instant};

use pepe_core::{Buffer, Encoding};

use crate::{
    app::{App, Event, FileEvent},
    chrome::{modal, modal::Ask, modal::ModalAction},
    editor::texts::msg::TextsMsg,
    files::{
        disk::changes::{
            Action, DiskChange, DiskCheck, DiskEventBatch, OWN, Question, ReloadedText, Reply,
            action, ask, check_against_disk, reply, sort_out,
        },
        disk::save::stamp,
    },
    guard::{AfterSave, msg::GuardMsg},
    keymap::msg::Press,
    paint::Focus,
    platform::Change,
    project::session,
    text::Phrase,
    viewers::ViewKind,
};

impl App {
    /// Изменения на диске `sorted`: ответы о записанных файлах устаревают у git, о записанных
    /// не редактором - и у языковых серверов (своя запись им уже известна). Потерянные события
    /// и изменения в самом git делают устаревшим всё.
    pub(crate) fn invalidate(&mut self, sorted: &DiskEventBatch, lost: bool) {
        let git = |path: &PathBuf| path.components().any(|part| part.as_os_str() == ".git");
        if lost || sorted.foreign.iter().any(git) {
            return self.outdate_all();
        }
        self.parts.review.stale(Some(&sorted.tabs));
        if sorted.scope {
            self.parts.review.stale(None);
        }
        self.parts.lsp.stale(Some(&sorted.foreign));
    }

    /// Устаревают все ответы на долгие вопросы: ветка сменилась, события диска потеряны.
    pub(crate) fn outdate_all(&mut self) {
        self.parts.review.stale(None);
        self.parts.lsp.stale(None);
        self.parts.search.mark_stale();
    }

    /// Ядро сообщило об изменениях путей `changes`; `lost` - часть событий потеряна, и всё
    /// сверяется заново.
    pub(crate) fn disk_changed(&mut self, changes: Vec<Change>, lost: bool) {
        let now = Instant::now();
        let writing = self.parts.disk.own_writes(now, OWN);
        let mut sorted = sort_out(changes, |path| writing.contains(path));
        sorted.scope |= lost;
        let declared: Vec<PathBuf> = match lost {
            true => self.parts.nav.declared_files(),
            false => sorted.tabs.clone(),
        };
        self.forget_hierarchy(declared.iter().map(PathBuf::as_path));
        self.invalidate(&sorted, lost);
        self.send(crate::vcs::msg::VcsMsg::Stale { heads: false });
        if !lost {
            // Своя запись могла попасть под чужую правку (форматтер на сохранение): вкладки
            // сверяются по отметке диска всегда.
            let tabs: Vec<usize> = (sorted.tabs.iter())
                .filter_map(|path| self.parts.panes.index_of(path))
                .collect();
            self.recheck_all(&tabs);
        }
        if sorted.foreign.is_empty() && !lost {
            return;
        }
        // Найденное поиском по проекту и его предпросмотр могли устареть.
        self.parts.search.mark_stale();
        self.check_changed(&sorted);
        if lost {
            return self.sync();
        }
        // Перечитывается показанный каталог, в котором путь появился или пропал.
        let dirs = self.parts.files.shown_parents(&sorted.moved);
        self.within(
            |parts| &mut parts.files,
            |files, fx| files.list_all(dirs, fx),
        );
    }

    /// Свои проверки после перемен на диске `sorted`: изменившиеся файлы, а при появлении,
    /// пропаже файла или смене индекса git в области изменённых файлов - вся область.
    fn check_changed(&mut self, sorted: &DiskEventBatch) {
        if self.parts.config.settings().checks.is_empty() {
            return;
        }
        if sorted.scope && !self.parts.config.settings().whole_project {
            return self.check_scope();
        }
        // Удалённые файлы отсеет рабочий поток проверок: диск - не в UI-потоке.
        let targets: Vec<_> = (sorted.foreign.iter())
            .filter(|path| self.parts.panes.index_of(path).is_none())
            .map(|path| crate::lang::diag::checks::Target {
                path: path.clone(),
                text: None,
            })
            .collect();
        if !targets.is_empty() {
            self.run_checks(targets, false);
        }
    }

    /// Сверяет файл вкладки `index` с диском в фоновом потоке; итог приходит событием
    /// `Rechecked`. Новый текст читается, только если во вкладке нет правок.
    pub(crate) fn recheck(&self, index: usize) {
        self.recheck_all(&[index]);
    }

    /// Сверяет файлы вкладок `indexes` с диском одним фоновым потоком.
    pub(crate) fn recheck_all(&self, indexes: &[usize]) {
        let asked: Vec<_> = (indexes.iter())
            .map(|&index| &self.parts.texts[&self.parts.panes[index]])
            // Стенограмму работающего чата ведёт сам чат: её вкладка полнее файла на диске.
            // Файл не в UTF-8 не перечитывается; картинка, PDF и архив сверяются.
            .filter(|editor| {
                let path = editor.buffer().path();
                (editor.buffer().is_supported() || !ViewKind::of(path).edits_text())
                    && !self.parts.disk.live(path)
            })
            .map(|editor| {
                let path = editor.buffer().path().to_owned();
                let known = self.parts.disk.stamp(&path);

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
        let Some(index) = self.parts.panes.index_of(&path) else {
            return;
        };
        let dirty = self.parts.texts[&self.parts.panes[index]].is_dirty();
        let (read, stamp) = match outcome {
            DiskCheck::Gone => {
                let deleted = |disk: &mut crate::files::disk::Disk, fx: &mut _| {
                    disk.disk_changed(path, DiskChange::Deleted, fx);
                };
                self.within(|parts| &mut parts.disk, deleted);
                return self.redraw();
            }
            DiskCheck::Changed(_, stamp) if !ViewKind::of(&path).edits_text() => {
                self.parts.disk.set_stamp(&path, stamp);
                return self.within(
                    |parts| &mut parts.viewers,
                    |viewers, fx| viewers.reread(path, fx),
                );
            }
            DiskCheck::Changed(read, stamp) => (read, stamp),
        };
        match (action(&read, dirty), read) {
            (Action::Reload, ReloadedText::Text(buffer)) => {
                self.reloaded(buffer, state, stamp, false)
            }
            (Action::Ask, _) => {
                let changed = |disk: &mut crate::files::disk::Disk, fx: &mut _| {
                    disk.disk_changed(path, DiskChange::Changed, fx);
                };
                self.within(|parts| &mut parts.disk, changed);
            }
            (Action::Recheck, _) => self.recheck(index),
            (Action::Fail, ReloadedText::Failed(error)) => {
                // Отметка запомнена: следующая сверка не прочитает файл снова, пока он не
                // изменится.
                if let Some(stamp) = stamp {
                    self.parts.disk.set_stamp(&path, Some(stamp));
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
        let editor = self.parts.texts.shown()?;
        let disk = self.parts.disk.disk(editor.buffer().path())?;

        let name = editor
            .buffer()
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());

        Some(ask(disk, editor.is_dirty(), name.unwrap_or_default()))
    }

    /// Клавиша при открытом вопросе: стрелки и Tab выбирают кнопку, Enter нажимает её.
    pub(crate) fn question_key(&mut self, press: &Press) -> bool {
        let Some(question) = self.question() else {
            return true;
        };
        let focus = Focus::Button(question.focus(self.parts.disk.answer_at()));
        let shape = (0, question.buttons.len(), None);
        match crate::chrome::modal::key(focus, press.act, shape) {
            ModalAction::Moved(Focus::Button(button)) => self.parts.disk.answer_on(Some(button)),
            ModalAction::Press(button) => {
                self.answer(button);
                return true;
            }
            _ => return true,
        }
        self.redraw();

        true
    }

    /// Нажата кнопка `button` вопроса о файле показанной вкладки.
    pub(crate) fn answer(&mut self, button: usize) {
        let Some(editor) = self.parts.texts.shown() else {
            return;
        };
        let path = editor.buffer().path().to_owned();
        let (Some(disk), dirty) = (self.parts.disk.disk(&path), editor.is_dirty()) else {
            return;
        };
        self.parts.disk.answer_on(None);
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
                self.within(
                    |parts| &mut parts.disk,
                    |disk, fx| disk.forget_disk(&path, fx),
                );
                // Без отметки диска запись не сверяет файл с прочитанным: пишет поверх.
                self.parts.disk.set_stamp(&path, None);
                self.send(GuardMsg::Save(Some(vec![path])));
            }
            Reply::Close => self.send(TextsMsg::Drop(vec![path])),
        }
        self.redraw();
    }
}

impl App {
    /// Выполняет решение `Guard` о закрытии окна: вопрос о правках или выход.
    pub(crate) fn follow(&mut self, next: AfterSave) {
        match next {
            AfterSave::Ask => {
                let dirty = (self
                    .parts
                    .texts
                    .ordered(self.parts.panes.tabs())
                    .into_iter())
                .filter(|editor| editor.is_dirty())
                .map(|editor| editor.buffer().path().to_owned())
                .collect();
                self.send(GuardMsg::Unsaved {
                    paths: dirty,
                    exit: true,
                });
            }
            AfterSave::Exit => {
                self.keep(session::SaveTiming::Exit);
                self.fuse.leave();
            }
            AfterSave::Stay => {}
        }
    }
}

impl App {
    /// Выбрано "перечитать файл `path` в кодировке `encoding`": с правками - вопрос.
    pub(crate) fn reread_in(&mut self, path: PathBuf, encoding: Encoding) {
        let Some(index) = self.parts.panes.index_of(&path) else {
            return;
        };
        if !self.parts.texts[&self.parts.panes[index]].is_dirty() {
            return self.reread(path, encoding);
        }
        let question = modal::reread(&path, encoding);
        let ask = Ask::Reread(path, encoding);
        let focus = Focus::Button(modal::GO);
        self.within(
            |parts| &mut parts.popup,
            |popup, fx| popup.ask(question, focus, ask, fx),
        );
    }

    /// Перечитывает файл `path` с диска в кодировке `encoding`: текст вкладки заменяется,
    /// правки пропадают. Байты, которые в ней не читаются, - отказ, вкладка остаётся как была.
    pub(crate) fn reread(&mut self, path: PathBuf, encoding: Encoding) {
        let Some(index) = self.parts.panes.index_of(&path) else {
            return;
        };
        let (state, proxy) = (
            self.parts.texts[&self.parts.panes[index]].state(),
            self.proxy.clone(),
        );
        proxy.spawn(move || {
            let read = crate::infra::util::regular(&path, crate::infra::util::WHOLE)
                .and_then(|()| Buffer::open_in(&path, Some(encoding)))
                .map_err(|error| format!("{}: {error}", path.display()))
                .and_then(|buffer| match buffer.encoding().without_bom() == encoding {
                    true => Ok(buffer),
                    false => Err(Phrase::NotReadIn {
                        path: &path.display(),
                        encoding: &encoding.name(),
                    }
                    .to_string()),
                });
            Event::File(FileEvent::Restored(read, state, stamp(&path)))
        });
    }
}
