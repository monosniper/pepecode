//! Маршрутизация к переменам на диске и сверке открытых текстов с диском.

use crate::chrome::notice::msg::NoticeMsg;
use std::{path::PathBuf, time::Instant};

use crate::{
    app::{App, Event, FileEvent},
    files::disk::{
        changes::{
            Action, DiskChange, DiskCheck, DiskEventBatch, OWN, ReloadedText, action,
            check_against_disk, sort_out,
        },
        msg::DiskMsg,
    },
    platform::Change,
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

                (path, known, editor.buffer().revision(), tab)
            })
            .collect();
        if asked.is_empty() {
            return;
        }
        let proxy = self.proxy.clone();
        crate::infra::guard::spawn("сверка с диском", move || {
            for (path, known, revision, tab) in asked {
                let Some(outcome) = check_against_disk(&path, known, tab) else {
                    continue;
                };
                // Ошибка отправки означает, что цикл событий уже завершён.
                if proxy
                    .send_event(Event::File(FileEvent::Rechecked(path, revision, outcome)))
                    .is_err()
                {
                    return;
                }
            }
        });
    }

    /// Итог сверки файла `path`, который был во вкладке с номером текста `revision`.
    pub(crate) fn rechecked(&mut self, path: PathBuf, revision: u64, outcome: DiskCheck) {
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
                let read = Ok((buffer, stamp));
                self.send(DiskMsg::Read {
                    path,
                    revision,
                    read,
                    force: false,
                });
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
                self.send(NoticeMsg::Fail(
                    Phrase::NotRead {
                        path: &path.display(),
                        error: &error,
                    }
                    .to_string(),
                ));
            }
            _ => {}
        }
        self.redraw();
    }
}
