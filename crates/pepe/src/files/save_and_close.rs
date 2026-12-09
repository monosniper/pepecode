//! Порядок записи файлов и закрытия окна: правки не теряются молча.

use crate::app::FileEvent;
use std::path::PathBuf;
use std::time::Instant;

use pepe_core::Editor;
use winit::event_loop::ActiveEventLoop;

use crate::app::{App, Event};
use crate::chrome::status::Work;
use crate::files::save;
use crate::project::session;
use crate::text::{Text, t};

const CLOSING: &str = t(Text::WindowClosesAfterSave);

/// Какие файлы писать: `None` - все с несохранёнными правками.
pub(crate) type Scope = Option<Vec<PathBuf>>;

/// Что делать после запроса закрыть окно или конца записи файла.
#[derive(Debug, PartialEq)]
pub(crate) enum Next {
    Stay,
    /// Начать запись файлов с несохранёнными правками.
    Save(Scope),
    /// Спросить о несохранённых правках.
    Ask,
    Exit,
}

/// Чего ждёт закрытие окна.
#[derive(Debug, PartialEq)]
enum Quit {
    /// Закрыть просили во время записи: после неё правки проверяются заново.
    Check,
    /// Выбор сделан в окошке: окно закрывается после удачной записи.
    Confirmed,
}

/// Запись файла и закрытие окна: следит, чтобы правки не терялись молча.
#[derive(Default)]
pub(crate) struct Guard {
    /// Идёт запись файла.
    saving: bool,
    /// За время записи запрошено ещё одно сохранение.
    resave: Option<Scope>,
    /// Окно закроется, как только завершится запись.
    quitting: Option<Quit>,
    /// Ошибка последней записи.
    pub(super) failure: Option<String>,
}

/// Два запроса записи в один: все файлы поглощают любой список, списки сливаются.
fn merge(before: Scope, after: Scope) -> Scope {
    let (mut before, after) = (before?, after?);
    for path in after {
        if !before.contains(&path) {
            before.push(path);
        }
    }

    Some(before)
}

impl Guard {
    /// Отказ последней записи.
    pub(crate) fn failure(&self) -> Option<&String> {
        self.failure.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn failed(&mut self, failure: String) {
        self.failure = Some(failure);
    }

    /// Запрос сохранения: записи идут по одной, повторный запрос ждёт конца текущей.
    pub(crate) fn save(&mut self, only: Scope) -> Next {
        if !std::mem::replace(&mut self.saving, true) {
            return Next::Save(only);
        }
        self.resave = Some(match self.resave.take() {
            Some(before) => merge(before, only),
            None => only,
        });

        Next::Stay
    }

    /// Конец записи с ошибкой `failure`; `dirty` - остались ли несохранённые правки.
    pub(crate) fn saved(&mut self, failure: Option<String>, dirty: bool) -> Next {
        self.saving = false;
        if failure.is_some() {
            // После отказа записи окно не закрывается, отложенное сохранение не пишет в обход
            // отказа.
            self.quitting = None;
            self.resave = None;
        }
        self.failure = failure;
        if let Some(only) = self.resave.take() {
            self.save(only)
        } else {
            match self.quitting.take() {
                Some(Quit::Check) => self.close(dirty),
                Some(Quit::Confirmed) => Next::Exit,
                None => Next::Stay,
            }
        }
    }

    /// Запрос закрыть окно: идущая запись дожидается, правки - вопрос.
    pub(crate) fn close(&mut self, dirty: bool) -> Next {
        if self.saving {
            self.quitting.get_or_insert(Quit::Check);
            Next::Stay
        } else if dirty {
            Next::Ask
        } else {
            Next::Exit
        }
    }

    /// Ответ окошка: записать `save` и закрыть окно; пустой список - закрыть сразу.
    pub(crate) fn quit(&mut self, save: Vec<PathBuf>) -> Next {
        if save.is_empty() {
            return Next::Exit;
        }
        self.quitting = Some(Quit::Confirmed);

        self.save(Some(save))
    }

    /// Действие пользователя: отложенное закрытие отменяется. Возвращает, изменилась ли строка
    /// статуса.
    pub(crate) fn acted(&mut self) -> bool {
        self.quitting.take().is_some()
    }

    /// Сообщение, которое занимает строку статуса целиком.
    pub(crate) fn notice(&self) -> Option<&'static str> {
        self.quitting.as_ref().map(|_| CLOSING)
    }
}

impl App {
    /// Выполняет решение `Guard`: пишет файлы с несохранёнными правками в фоновом потоке
    /// или закрывает окно.
    pub(crate) fn follow(&mut self, next: Next, event_loop: &ActiveEventLoop) {
        match next {
            Next::Save(only) => self.write_files(only),
            Next::Ask => {
                let dirty = (self.tabs.iter())
                    .filter(|editor| editor.is_dirty())
                    .map(|editor| editor.buffer().path().to_owned())
                    .collect();
                self.ask_unsaved(true, dirty);
            }
            Next::Exit => {
                self.keep(session::Keep::Exit);
                event_loop.exit();
            }
            Next::Stay => {}
        }
    }

    /// Пишет файлы `paths` с несохранёнными правками, как Ctrl+S: идущая запись дожидается.
    pub(crate) fn save_files(&mut self, paths: Vec<PathBuf>) {
        if let Next::Save(only) = self.guard.save(Some(paths)) {
            self.write_files(only);
        }
    }

    /// Пишет файлы `only` с несохранёнными правками в фоновом потоке. Идущая запись настроек и
    /// запись вкладок затёрли бы одна другую в файле настроек: вкладки ждут события `Tuned`.
    fn write_files(&mut self, only: Scope) {
        if self.busy.has(Work::Tuning) {
            return self.chrome.save_after_tuning(only);
        }
        self.begin(Work::Saving);
        let chosen = |editor: &Editor| {
            only.as_ref()
                .is_none_or(|paths| paths.iter().any(|path| editor.buffer().path() == path))
        };
        let dirty = (self.tabs.iter_mut()).filter(|editor| editor.is_dirty() && chosen(editor));
        let jobs: Vec<save::Job> = dirty
            .map(|editor| save::Job {
                known: self.file_ops.stamps.get(editor.buffer().path()).copied(),
                snapshot: editor.snapshot(),
                state: editor.state(),
            })
            .collect();
        let now = Instant::now();
        for job in &jobs {
            let path = job.snapshot.path().to_owned();
            self.file_ops.writing.insert(path, now);
        }
        let proxy = self.proxy.map(|written| match written {
            save::Written::Stamped(path, stamp) => Event::File(FileEvent::Stamped(path, stamp)),
            save::Written::Saved(saved) => Event::File(FileEvent::Saved(saved)),
        });
        self.saver = Some(save::spawn(jobs, proxy));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure() -> Option<String> {
        Some("отказ".into())
    }

    fn one(name: &str) -> Scope {
        Some(vec![PathBuf::from(name)])
    }

    #[test]
    fn close_with_unsaved_edits_asks() {
        let mut guard = Guard::default();
        assert_eq!(guard.close(false), Next::Exit);
        assert_eq!(guard.close(true), Next::Ask);
        assert_eq!(guard.close(true), Next::Ask);
        assert_eq!(guard.notice(), None);
        // "Не сохранять" и "сохранить ничего" закрывают сразу.
        assert_eq!(guard.quit(Vec::new()), Next::Exit);
    }

    #[test]
    fn saves_run_one_at_a_time() {
        let mut guard = Guard::default();
        assert_eq!(guard.save(None), Next::Save(None));
        assert_eq!(guard.save(None), Next::Stay);
        assert_eq!(guard.save(None), Next::Stay);
        assert_eq!(guard.saved(None, true), Next::Save(None));
        assert_eq!(guard.saved(None, false), Next::Stay);
        assert_eq!(guard.save(None), Next::Save(None));
    }

    #[test]
    fn delayed_saves_merge_their_files() {
        let mut guard = Guard::default();
        guard.save(None);
        guard.save(one("a"));
        assert_eq!(guard.saved(None, true), Next::Save(one("a")));
        guard.save(one("a"));
        guard.save(one("b"));
        let both = Some(vec![PathBuf::from("a"), PathBuf::from("b")]);
        assert_eq!(guard.saved(None, true), Next::Save(both));
        guard.save(one("a"));
        guard.save(None);
        assert_eq!(guard.saved(None, true), Next::Save(None));
    }

    #[test]
    fn confirmed_quit_exits_after_the_save_even_with_skipped_files() {
        let mut guard = Guard::default();
        assert_eq!(guard.quit(vec!["a".into()]), Next::Save(one("a")));
        assert_eq!(guard.notice(), Some(CLOSING));
        // Файл без флажка остался с правками - окно всё равно закрывается.
        assert_eq!(guard.saved(None, true), Next::Exit);
        // Идущая запись: выбранные файлы ждут её, выход - после них.
        let mut guard = Guard::default();
        guard.save(None);
        assert_eq!(guard.quit(vec!["a".into()]), Next::Stay);
        assert_eq!(guard.saved(None, true), Next::Save(one("a")));
        assert_eq!(guard.saved(None, true), Next::Exit);
        // Действие пользователя отменяет выход.
        let mut guard = Guard::default();
        guard.quit(vec!["a".into()]);
        assert!(guard.acted());
        assert_eq!(guard.saved(None, false), Next::Stay);
    }

    #[test]
    fn close_waits_for_a_running_save() {
        let mut guard = Guard::default();
        guard.save(None);
        assert_eq!(guard.close(true), Next::Stay);
        assert_eq!(guard.notice(), Some(CLOSING));
        assert_eq!(guard.saved(None, false), Next::Exit);
        // Правки, сделанные после снимка, не теряются: вместо выхода - вопрос.
        let mut guard = Guard::default();
        guard.save(None);
        guard.close(true);
        assert_eq!(guard.saved(None, true), Next::Ask);
    }

    #[test]
    fn failed_save_never_lets_the_window_close() {
        let mut guard = Guard::default();
        guard.quit(vec!["a".into()]);
        assert_eq!(guard.saved(failure(), true), Next::Stay);
        assert_eq!(guard.notice(), None);
        assert_eq!(guard.failure, failure());
        let mut guard = Guard::default();
        guard.save(None);
        guard.close(true);
        guard.save(None);
        assert_eq!(guard.saved(failure(), true), Next::Stay);
        // Ошибка гаснет после удачной записи.
        guard.save(None);
        guard.saved(None, false);
        assert_eq!(guard.failure, None);
    }
}
