//! Маршрутизация к переменам на диске, записи и кодировкам файлов.

use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
    time::Instant,
};

use pepe_core::{Buffer, Command, Editor, Encoding};
use winit::{event_loop::ActiveEventLoop, keyboard::Key};

use crate::{
    app::{App, Event, FileEvent},
    chrome::{
        menu::{Item, Kind, Menu},
        modal,
        modal::ModalAction,
        status::BackgroundWork,
    },
    files::{
        disk_changes::{
            Action, DiskChange, DiskCheck, DiskEventBatch, OWN, Question, ReloadedText, Reply,
            action, ask, check_against_disk, reply, sort_out,
        },
        save,
        save::stamp,
        save_and_close::{AfterSave, Scope},
    },
    paint,
    paint::Focus,
    platform::Change,
    project::session,
    text::{Phrase, Text, t},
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
        let shown = |dir: &Path| {
            dir == self.files.tree().root()
                || *dir == self.files.tree().root().join(".git")
                || (self.files.tree().nodes().iter()).any(|node| node.open && node.path == dir)
                || (self.tabs.iter()).any(|editor| editor.buffer().path().parent() == Some(dir))
        };
        let gone: Vec<&PathBuf> = dirs.iter().filter(|dir| !shown(dir)).collect();
        for dir in gone {
            self.files.unwatch(dir);
        }
    }

    /// Ядро сообщило об изменениях путей `changes`; `lost` - часть событий потеряна, и всё
    /// сверяется заново.
    pub(crate) fn disk_changed(&mut self, changes: Vec<Change>, lost: bool) {
        let now = Instant::now();
        let writing = self.file_ops.own_writes(now, OWN);
        let mut sorted = sort_out(changes, |path| writing.contains(path));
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
        let shown: HashSet<&Path> = std::iter::once(self.files.tree().root())
            .chain(
                (self.files.tree().nodes().iter())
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
                let known = self.file_ops.stamp(&path);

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
                self.file_ops.disk_changed(path, DiskChange::Deleted);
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
                self.file_ops.disk_changed(path, DiskChange::Changed);
            }
            (Action::Recheck, _) => self.recheck(index),
            (Action::Fail, ReloadedText::Failed(error)) => {
                // Отметка запомнена: следующая сверка не прочитает файл снова, пока он не
                // изменится.
                if let Some(stamp) = stamp {
                    self.file_ops.set_stamp(&path, Some(stamp));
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
        let disk = self.file_ops.disk(editor.buffer().path())?;

        let name = editor
            .buffer()
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());

        Some(ask(disk, editor.is_dirty(), name.unwrap_or_default()))
    }

    /// Клавиша при открытом вопросе: стрелки и Tab выбирают кнопку, Enter нажимает её.
    pub(crate) fn question_key(&mut self, key: &Key, event_loop: &ActiveEventLoop) {
        let Some(question) = self.question() else {
            return;
        };
        let focus = Focus::Button(question.focus(self.file_ops.answer_at()));
        let shift = self.mouse.modifiers().shift_key();
        let shape = (0, question.buttons.len(), None);
        match crate::chrome::modal::key(focus, key, shift, shape) {
            ModalAction::Moved(Focus::Button(button)) => self.file_ops.answer_on(Some(button)),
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
        let (Some(disk), dirty) = (self.file_ops.disk(&path), editor.is_dirty()) else {
            return;
        };
        self.file_ops.answer_on(None);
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
                self.file_ops.forget_disk(&path);
                // Без отметки диска запись не сверяет файл с прочитанным: пишет поверх.
                self.file_ops.set_stamp(&path, None);
                let next = self.guard.save(Some(vec![path]));
                self.follow(next, event_loop);
            }
            Reply::Close => self.drop_tabs(&[path]),
        }
        self.redraw();
    }
}

impl App {
    /// Выполняет решение `Guard`: пишет файлы с несохранёнными правками в фоновом потоке
    /// или закрывает окно.
    pub(crate) fn follow(&mut self, next: AfterSave, event_loop: &ActiveEventLoop) {
        match next {
            AfterSave::Save(only) => self.write_files(only),
            AfterSave::Ask => {
                let dirty = (self.tabs.iter())
                    .filter(|editor| editor.is_dirty())
                    .map(|editor| editor.buffer().path().to_owned())
                    .collect();
                self.ask_unsaved(true, dirty);
            }
            AfterSave::Exit => {
                self.keep(session::SaveTiming::Exit);
                event_loop.exit();
            }
            AfterSave::Stay => {}
        }
    }

    /// Пишет файлы `paths` с несохранёнными правками, как Ctrl+S: идущая запись дожидается.
    pub(crate) fn save_files(&mut self, paths: Vec<PathBuf>) {
        if let AfterSave::Save(only) = self.guard.save(Some(paths)) {
            self.write_files(only);
        }
    }

    /// Пишет файлы `only` с несохранёнными правками в фоновом потоке. Идущая запись настроек и
    /// запись вкладок затёрли бы одна другую в файле настроек: вкладки ждут события `SettingsWritten`.
    pub(crate) fn write_files(&mut self, only: Scope) {
        if self.busy.has(BackgroundWork::SavingSettings) {
            return self.chrome.save_after_settings_write(only);
        }
        self.begin(BackgroundWork::Saving);
        let chosen = |editor: &Editor| {
            only.as_ref()
                .is_none_or(|paths| paths.iter().any(|path| editor.buffer().path() == path))
        };
        let dirty = (self.tabs.iter_mut()).filter(|editor| editor.is_dirty() && chosen(editor));
        let jobs: Vec<save::Job> = dirty
            .map(|editor| save::Job {
                known: self.file_ops.stamp(editor.buffer().path()),
                snapshot: editor.snapshot(),
                state: editor.state(),
            })
            .collect();
        let now = Instant::now();
        for job in &jobs {
            let path = job.snapshot.path().to_owned();
            self.file_ops.writing(path, now);
        }
        let proxy = self.proxy.map(|written| match written {
            save::SaveEvent::Stamped(path, stamp) => Event::File(FileEvent::StampRead(path, stamp)),
            save::SaveEvent::Saved(saved) => Event::File(FileEvent::Saved(saved)),
        });
        self.guard.writing(save::spawn(jobs, proxy));
    }
}

impl App {
    /// Щелчок по кодировке в строке статуса: меню "перечитать" и "сохранить" над ней.
    pub(crate) fn encoding_menu(&mut self) {
        let Some(path) = self.tabs.shown_path().map(PathBuf::from) else {
            return;
        };
        let rows = [Text::RereadInEncoding, Text::SaveInEncoding]
            .map(|text| Item::plain(t(text), ""))
            .into();
        self.status_menu(Menu::new((0.0, 0.0), rows, Kind::Encoding(path)));
    }

    /// Строка меню кодировки: список кодировок, в которые файл `path` перечитывается
    /// (`reread`) или сохраняется; нынешняя выбрана и отмечена галочкой.
    pub(crate) fn encodings_menu(&mut self, path: PathBuf, reread: bool) {
        let Some(index) = self.tabs.index_of(&path) else {
            return;
        };
        let mut now = self.tabs[index].buffer().encoding();
        let list: Vec<Encoding> = match reread {
            true => {
                now = now.without_bom();
                Encoding::readable().collect()
            }
            false => Encoding::writable().collect(),
        };
        let rows = (list.iter())
            .map(|&encoding| Item {
                sign: (encoding == now).then_some(paint::Sign::Icon(paint::Icon::Check)),
                ..Item::plain(encoding.name(), "")
            })
            .collect();
        let picked = list.iter().position(|&encoding| encoding == now);
        let mut menu = Menu::new((0.0, 0.0), rows, Kind::Encodings { path, reread, list });
        menu.picked = picked.unwrap_or(0);
        menu.scroll.show(menu.picked, crate::chrome::menu::FEW);
        self.status_menu(menu);
    }

    /// Открывает меню `menu` над кодировкой в строке статуса.
    pub(crate) fn status_menu(&mut self, menu: Menu) {
        let Some(item) = self.painter.hits().find(paint::Target::Encoding) else {
            return;
        };
        let at = (
            f64::from(item.rect.left),
            f64::from(item.rect.top) + self.line_px(),
        );
        self.show_menu(Menu {
            at,
            window: true,
            ..menu
        });
    }

    /// Выбрано "перечитать файл `path` в кодировке `encoding`": с правками - вопрос.
    pub(crate) fn reread_in(&mut self, path: PathBuf, encoding: Encoding) {
        let Some(index) = self.tabs.index_of(&path) else {
            return;
        };
        match self.tabs[index].is_dirty() {
            true => self.ask_reread(path, encoding),
            false => self.reread(path, encoding),
        }
    }

    /// Перечитывает файл `path` с диска в кодировке `encoding`: текст вкладки заменяется,
    /// правки пропадают. Байты, которые в ней не читаются, - отказ, вкладка остаётся как была.
    pub(crate) fn reread(&mut self, path: PathBuf, encoding: Encoding) {
        let Some(index) = self.tabs.index_of(&path) else {
            return;
        };
        let (state, proxy) = (self.tabs[index].state(), self.proxy.clone());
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

    /// Сохраняет файл `path` в кодировке `encoding`: пункт меню кодировки и ответ на вопрос
    /// о знаке, которого нет в кодировке файла.
    pub(crate) fn save_in(&mut self, path: PathBuf, encoding: Encoding) {
        let Some(index) = self.tabs.index_of(&path) else {
            return;
        };
        self.tabs[index].apply(Command::Encode(encoding));
        self.save_files(vec![path]);
        self.redraw();
    }

    /// Запись файла `path` отказалась: знака `sign` нет в кодировке файла.
    pub(crate) fn unencodable(&mut self, path: PathBuf, sign: char) {
        let Some(index) = self.tabs.index_of(&path) else {
            return;
        };
        let encoding = self.tabs[index].buffer().encoding();
        self.ask_unencodable(modal::Unencodable {
            path,
            sign,
            encoding,
        });
    }
}
