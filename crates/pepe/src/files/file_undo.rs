//! Отмена и повтор действий с файлами в дереве: перенос, копирование, переименование, создание,
//! удаление в корзину. История - на сеанс; шаги идут на диске в фоне, вкладки и дерево следуют
//! за ними тем же путём, что и за самим действием (`App::file_op_done`).

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::infra::util::name;
use crate::text::{Phrase, Text, t};
use crate::{app::App, files::file_ops::FileOpResult};

/// Отпечаток файла или папки со всем содержимым: последняя правка, число путей, байты.
pub type Mark = (SystemTime, u64, u64);

/// Шаг на диске; сделанный, он даёт обратный себе шаг.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    /// Убрать в корзину, если отпечаток пути всё ещё `mark`.
    Trash {
        path: PathBuf,
        mark: Option<Mark>,
    },
    /// Вернуть из корзины (`uri` - адрес в ней) на место `path`.
    Restore {
        path: PathBuf,
        uri: String,
    },
}

/// Одно действие: как оно называется и шаги его отмены по порядку.
struct Record {
    what: String,
    steps: Vec<Step>,
}

/// История действий с файлами.
#[derive(Default)]
pub(crate) struct History {
    undo: Vec<Record>,
    redo: Vec<Record>,
    /// Отмена или повтор идут на диске.
    busy: bool,
}

impl History {
    /// Сделано новое действие `what` с шагами отмены `steps`: повторять больше нечего.
    pub(crate) fn record(&mut self, what: String, steps: Vec<Step>) {
        if steps.is_empty() {
            return;
        }
        self.undo.push(Record { what, steps });
        self.redo.clear();
    }
}

/// Итог отмены (`back`) или повтора: сделанное для дерева и вкладок, обратные шаги, несделанные
/// шаги и отказ.
pub struct UndoOutcome {
    what: String,
    back: bool,
    effects: Vec<FileOpResult>,
    inverse: Vec<Step>,
    left: Vec<Step>,
    failed: Option<String>,
}

impl App {
    /// Ctrl+Z (`back`) и Ctrl+Shift+Z в дереве.
    pub(crate) fn undo_files(&mut self, back: bool) {
        let history = &mut self.file_ops.history;
        if history.busy {
            return self.show_notice(t(Text::UndoBusy).into());
        }
        let stack = match back {
            true => &mut history.undo,
            false => &mut history.redo,
        };
        let Some(record) = stack.pop() else {
            return self.show_notice(match back {
                true => t(Text::NothingToUndo).into(),
                false => t(Text::NothingToRedo).into(),
            });
        };
        let dirty = record.steps.iter().find_map(|step| match step {
            Step::Trash { path, .. } => (self.tabs.iter())
                .any(|editor| editor.is_dirty() && editor.buffer().path().starts_with(path))
                .then(|| name(path)),
            _ => None,
        });
        if let Some(dirty) = dirty {
            stack.push(record);
            return self.show_notice(Phrase::UnsavedIn(&dirty).to_string());
        }
        history.busy = true;
        self.file(move || Ok(FileOpResult::Undone(run(record, back))));
    }

    /// Отмена или повтор сделаны на диске: дерево и вкладки следуют за каждым шагом, обратные
    /// шаги ложатся в другую историю, несделанные остаются.
    pub(crate) fn undone(&mut self, ran: UndoOutcome) {
        for effect in ran.effects {
            self.file_op_done(effect);
        }
        let history = &mut self.file_ops.history;
        history.busy = false;
        let (same, other) = match ran.back {
            true => (&mut history.undo, &mut history.redo),
            false => (&mut history.redo, &mut history.undo),
        };
        let what = ran.what;
        if !ran.left.is_empty() {
            same.push(Record {
                what: what.clone(),
                steps: ran.left,
            });
        }
        if !ran.inverse.is_empty() {
            other.push(Record {
                what: what.clone(),
                steps: ran.inverse,
            });
        }
        let back = ran.back;
        match ran.failed {
            Some(reason) => self.fail(
                Phrase::NotDone {
                    back,
                    what: &what,
                    reason: &reason,
                }
                .to_string(),
            ),
            None => self.show_notice(Phrase::Done { back, what: &what }.to_string()),
        }
    }
}

/// Делает шаги записи по порядку до первого отказа.
fn run(record: Record, back: bool) -> UndoOutcome {
    let mut ran = UndoOutcome {
        what: record.what,
        back,
        effects: Vec::new(),
        inverse: Vec::new(),
        left: Vec::new(),
        failed: None,
    };
    let mut steps = record.steps.into_iter();
    for step in steps.by_ref() {
        match take(&step) {
            Ok((effect, inverse)) => {
                ran.effects.push(effect);
                ran.inverse.splice(0..0, inverse);
            }
            Err(reason) => {
                ran.failed = Some(reason);
                ran.left.push(step);
                break;
            }
        }
    }
    ran.left.extend(steps);

    ran
}

/// Делает шаг: что сделано для дерева и вкладок и обратный шаг. Путь, изменённый или занятый
/// с тех пор, не трогается.
fn take(step: &Step) -> Result<(FileOpResult, Option<Step>), String> {
    let exists = |path: &Path| path.symlink_metadata().is_ok();
    match step {
        Step::Move { from, to } => {
            if !exists(from) {
                return Err(Phrase::NotInPlace(&name(from)).to_string());
            }
            if exists(to) {
                return Err(Phrase::PlaceTaken(&name(to)).to_string());
            }
            crate::files::file_moves::move_one(from, to)
                .map_err(|error| format!("{}: {error}", name(from)))?;
            let effect = FileOpResult::Transferred {
                copy: false,
                pairs: vec![(from.clone(), to.clone())],
                failed: Vec::new(),
                undo: Vec::new(),
            };
            let inverse = Step::Move {
                from: to.clone(),
                to: from.clone(),
            };

            Ok((effect, Some(inverse)))
        }
        Step::Trash { path, mark: was } => {
            if !exists(path) {
                return Err(Phrase::Gone(&name(path)).to_string());
            }
            if mark(path) != *was {
                return Err(Phrase::ChangedSince(&name(path)).to_string());
            }
            let uri = crate::platform::trash(path)?;
            let inverse = uri.map(|uri| Step::Restore {
                path: path.clone(),
                uri,
            });

            Ok((FileOpResult::Trashed(path.clone(), Vec::new()), inverse))
        }
        Step::Restore { path, uri } => {
            if exists(path) {
                return Err(Phrase::PlaceTaken(&name(path)).to_string());
            }
            crate::platform::restore(uri)
                .map_err(|_| Phrase::NotInTrash(&name(path)).to_string())?;
            let inverse = Step::Trash {
                path: path.clone(),
                mark: mark(path),
            };

            Ok((
                FileOpResult::Created(path.clone(), path.is_dir(), Vec::new()),
                Some(inverse),
            ))
        }
    }
}

/// Отпечаток `path` со всем содержимым; ссылки не раскрываются.
pub(crate) fn mark(path: &Path) -> Option<Mark> {
    let meta = path.symlink_metadata().ok()?;
    let mut sum = (meta.modified().ok()?, 1, meta.len());
    if meta.is_dir() {
        for entry in fs::read_dir(path).ok()? {
            let (time, count, bytes) = mark(&entry.ok()?.path())?;
            sum = (sum.0.max(time), sum.1 + count, sum.2 + bytes);
        }
    }

    Some(sum)
}

/// Название действия над парами путей для строки статуса.
pub(crate) fn about(act: Text, pairs: &[(PathBuf, PathBuf)]) -> String {
    match pairs {
        [(from, _)] => Phrase::Act {
            act,
            name: &name(from),
        }
        .to_string(),
        _ => Phrase::ActCount {
            act,
            count: pairs.len(),
        }
        .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Event;
    use crate::app::FileEvent;
    use crate::infra::util::{TempDir, has_program};
    use pepe_core::{Buffer, Command, Editor, Entry};
    use std::sync::mpsc::Receiver;

    /// Проект во временной папке: папка `box/` и файл `a.rs`, открытый во вкладке.
    fn project() -> (TempDir, App, Receiver<Event>) {
        let dir = TempDir::new("undo");
        fs::create_dir(dir.join("box")).unwrap();
        fs::write(dir.join("a.rs"), "a").unwrap();
        let (mut app, events) = crate::app::tests::headless();
        app.files.open_project(dir.to_path_buf());
        let entry = |name: &str, dir| Entry {
            name: name.into(),
            dir,
        };
        app.files
            .tree
            .list(&dir, vec![entry("box", true), entry("a.rs", false)]);
        app.tabs
            .push(Editor::new(Buffer::open(&dir.join("a.rs")).unwrap()));

        (dir, app, events)
    }

    /// Принимает события работы с диском до итога действия, отмены или повтора.
    /// Настоящая корзина машины: есть `gio` и это не CI (там корзины для временных каталогов нет).
    fn machine_trash() -> bool {
        if std::env::var_os("CI").is_some() {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "тест пропущен: на CI нет корзины");
            return false;
        }

        has_program("gio")
    }

    fn settle(app: &mut App, events: &Receiver<Event>) {
        let wait = std::time::Duration::from_secs(20);
        while let Ok(event) = events.recv_timeout(wait) {
            if let Event::File(FileEvent::FileOp(Ok(result))) = event {
                let last = !matches!(result, FileOpResult::DestinationsChecked(_));
                app.file_op_done(result);
                if last {
                    return;
                }
            }
        }
        panic!("итога нет");
    }

    #[test]
    fn undone_move_brings_the_file_and_its_tab_back_and_redo_moves_again() {
        let (dir, mut app, events) = project();
        let (home, moved) = (dir.join("a.rs"), dir.join("box/a.rs"));
        app.transfer(vec![home.clone()], dir.join("box"), false);
        settle(&mut app, &events);
        assert_eq!(app.tabs[0].buffer().path(), moved);
        app.undo_files(true);
        settle(&mut app, &events);
        assert!(home.exists() && !moved.exists());
        assert_eq!(app.tabs[0].buffer().path(), home);
        assert_eq!(app.notice.as_deref(), Some("отменено: перенос a.rs"));
        app.undo_files(false);
        settle(&mut app, &events);
        assert!(moved.exists());
        assert_eq!(app.tabs[0].buffer().path(), moved);
        // Место занято с тех пор: отмена не делается, запись остаётся.
        fs::write(&home, "new").unwrap();
        app.undo_files(true);
        settle(&mut app, &events);
        assert!(moved.exists());
        assert_eq!(fs::read_to_string(&home).unwrap(), "new");
        assert_eq!(app.file_ops.history.undo.len(), 1);
        app.undo_files(false);
        assert_eq!(app.notice.as_deref(), Some("в дереве повторять нечего"));
    }

    #[test]
    fn undone_copy_goes_to_the_trash_unless_changed_and_redo_brings_it_back() {
        if !machine_trash() {
            return;
        }
        let (dir, mut app, events) = project();
        app.transfer(vec![dir.join("a.rs")], dir.join("box"), true);
        settle(&mut app, &events);
        let copy = dir.join("box/a.rs");
        assert!(copy.exists());
        let record = &app.file_ops.history.undo[0];
        assert!(matches!(&record.steps[..], [Step::Trash { path, .. }] if *path == copy));
        // Копия с несохранённой правкой во вкладке не убирается.
        let mut edited = Editor::new(Buffer::open(&copy).unwrap());
        edited.apply(Command::Insert("b".into()));
        app.tabs.push(edited);
        app.undo_files(true);
        assert!(copy.exists());
        app.tabs.pop();
        app.undo_files(true);
        settle(&mut app, &events);
        assert!(!copy.exists());
        app.undo_files(false);
        settle(&mut app, &events);
        assert_eq!(fs::read_to_string(&copy).unwrap(), "a");
        // Изменённая с тех пор копия остаётся.
        fs::write(&copy, "changed").unwrap();
        app.undo_files(true);
        settle(&mut app, &events);
        assert!(copy.exists());
        assert_eq!(
            app.notice.as_deref(),
            Some("не отменено: копирование a.rs: a.rs изменён с тех пор")
        );
    }

    #[test]
    fn undone_delete_returns_the_file_and_redo_deletes_it_again() {
        if !machine_trash() {
            return;
        }
        let (dir, mut app, events) = project();
        let file = dir.join("a.rs");
        app.trash_now(file.clone());
        settle(&mut app, &events);
        assert!(!file.exists() && app.tabs.is_empty());
        app.undo_files(true);
        settle(&mut app, &events);
        assert_eq!(fs::read_to_string(&file).unwrap(), "a");
        app.undo_files(false);
        settle(&mut app, &events);
        assert!(!file.exists());
        app.undo_files(true);
        settle(&mut app, &events);
        assert!(file.exists());
    }

    #[test]
    fn undone_creation_removes_the_new_folders_too() {
        if !machine_trash() {
            return;
        }
        let (dir, mut app, events) = project();
        app.ask_create(false);
        app.find.prompt_mut().unwrap().field.set("new/b.rs".into());
        app.create();
        settle(&mut app, &events);
        assert!(dir.join("new/b.rs").exists());
        app.undo_files(true);
        settle(&mut app, &events);
        assert!(!dir.join("new").exists());
        app.undo_files(false);
        settle(&mut app, &events);
        assert!(dir.join("new/b.rs").exists());
    }

    #[test]
    fn run_keeps_the_steps_after_a_refusal() {
        let dir = TempDir::new("undo-run");
        fs::write(dir.join("a"), "a").unwrap();
        let step = |from: &str, to: &str| Step::Move {
            from: dir.join(from),
            to: dir.join(to),
        };
        let record = Record {
            what: "перенос".into(),
            steps: vec![step("a", "b"), step("x", "y"), step("b", "c")],
        };
        let ran = run(record, true);
        assert!(dir.join("b").exists());
        assert_eq!(ran.inverse, vec![step("b", "a")]);
        assert_eq!(ran.left, vec![step("x", "y"), step("b", "c")]);
        assert_eq!(ran.failed.as_deref(), Some("x уже не на месте"));
    }
}
