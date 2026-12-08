//! Отмена и повтор действий с файлами в дереве: перенос, копирование, переименование, создание,
//! удаление в корзину. История - на сеанс; шаги идут на диске в фоне, вкладки и дерево следуют
//! за ними тем же путём, что и за самим действием (`App::filed`).

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use super::{App, file_ops::Filed};
use crate::{
    process::{self, LOCAL},
    util::name,
};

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
pub(super) struct History {
    undo: Vec<Record>,
    redo: Vec<Record>,
    /// Отмена или повтор идут на диске.
    busy: bool,
}

impl History {
    /// Сделано новое действие `what` с шагами отмены `steps`: повторять больше нечего.
    pub(super) fn record(&mut self, what: String, steps: Vec<Step>) {
        if steps.is_empty() {
            return;
        }
        self.undo.push(Record { what, steps });
        self.redo.clear();
    }
}

/// Итог отмены (`back`) или повтора: сделанное для дерева и вкладок, обратные шаги, несделанные
/// шаги и отказ.
pub struct Ran {
    what: String,
    back: bool,
    effects: Vec<Filed>,
    inverse: Vec<Step>,
    left: Vec<Step>,
    failed: Option<String>,
}

impl App {
    /// Ctrl+Z (`back`) и Ctrl+Shift+Z в дереве.
    pub(super) fn undo_files(&mut self, back: bool) {
        let history = &mut self.file_ops.history;
        if history.busy {
            return self.say("прошлая отмена ещё идёт".into());
        }
        let stack = match back {
            true => &mut history.undo,
            false => &mut history.redo,
        };
        let Some(record) = stack.pop() else {
            return self.say(match back {
                true => "в дереве отменять нечего".into(),
                false => "в дереве повторять нечего".into(),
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
            return self.say(format!(
                "в \"{dirty}\" несохранённые правки: сначала сохраните или закройте вкладку"
            ));
        }
        history.busy = true;
        self.file(move || Ok(Filed::Undone(run(record, back))));
    }

    /// Отмена или повтор сделаны на диске: дерево и вкладки следуют за каждым шагом, обратные
    /// шаги ложатся в другую историю, несделанные остаются.
    pub(super) fn undone(&mut self, ran: Ran) {
        for effect in ran.effects {
            self.filed(effect);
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
        let done = if ran.back {
            "отменено"
        } else {
            "повторено"
        };
        match ran.failed {
            Some(reason) => self.fail(format!("не {done}: {what}: {reason}")),
            None => self.say(format!("{done}: {what}")),
        }
    }
}

/// Делает шаги записи по порядку до первого отказа.
fn run(record: Record, back: bool) -> Ran {
    let mut ran = Ran {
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
fn take(step: &Step) -> Result<(Filed, Option<Step>), String> {
    let exists = |path: &Path| path.symlink_metadata().is_ok();
    match step {
        Step::Move { from, to } => {
            if !exists(from) {
                return Err(format!("{} уже не на месте", name(from)));
            }
            if exists(to) {
                return Err(format!("место {} уже занято", name(to)));
            }
            super::file_moves::move_one(from, to)
                .map_err(|error| format!("{}: {error}", name(from)))?;
            let effect = Filed::Carried {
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
                return Err(format!("{} уже нет", name(path)));
            }
            if mark(path) != *was {
                return Err(format!("{} изменён с тех пор", name(path)));
            }
            let uri = to_trash(path)?;
            let inverse = uri.map(|uri| Step::Restore {
                path: path.clone(),
                uri,
            });

            Ok((Filed::Gone(path.clone(), Vec::new()), inverse))
        }
        Step::Restore { path, uri } => {
            if exists(path) {
                return Err(format!("место {} уже занято", name(path)));
            }
            let restore = [
                OsStr::new("trash"),
                OsStr::new("--restore"),
                OsStr::new(uri),
            ];
            process::call("gio", &restore, None, None, LOCAL)
                .map_err(|_| format!("{} в корзине уже нет", name(path)))?;
            let inverse = Step::Trash {
                path: path.clone(),
                mark: mark(path),
            };

            Ok((
                Filed::Made(path.clone(), path.is_dir(), Vec::new()),
                Some(inverse),
            ))
        }
    }
}

/// Отпечаток `path` со всем содержимым; ссылки не раскрываются.
pub(super) fn mark(path: &Path) -> Option<Mark> {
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

/// Убирает `path` в корзину через `gio trash`; возвращает адрес в корзине, если он нашёлся.
pub(super) fn to_trash(path: &Path) -> Result<Option<String>, String> {
    let before = trashed(path);
    let trash = [OsStr::new("trash"), OsStr::new("--"), path.as_os_str()];
    process::call("gio", &trash, None, None, LOCAL)
        .map_err(|reason| format!("корзина: {}: {reason}", path.display()))?;

    Ok(trashed(path).into_iter().find(|uri| !before.contains(uri)))
}

/// Адреса в корзине того, что лежало в `path`.
fn trashed(path: &Path) -> Vec<String> {
    let real = (path.parent().and_then(|dir| fs::canonicalize(dir).ok()))
        .zip(path.file_name())
        .map(|(dir, name)| dir.join(name));
    let list = [OsStr::new("trash"), OsStr::new("--list")];
    let listed = process::call("gio", &list, None, None, LOCAL).unwrap_or_default();

    (listed.lines())
        .filter_map(|line| line.split_once('\t'))
        .filter(|(_, from)| Path::new(from) == path || Some(Path::new(from)) == real.as_deref())
        .map(|(uri, _)| uri.to_owned())
        .collect()
}

/// Название действия над парами путей для строки статуса.
pub(super) fn about(verb: &str, pairs: &[(PathBuf, PathBuf)]) -> String {
    match pairs {
        [(from, _)] => format!("{verb} {}", name(from)),
        _ => format!("{verb}: {}", pairs.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Event;
    use crate::util::TempDir;
    use pepe_core::{Buffer, Command, Editor, Entry, Tree};
    use std::sync::mpsc::Receiver;

    /// Проект во временной папке: папка `box/` и файл `a.rs`, открытый во вкладке.
    fn project() -> (TempDir, App, Receiver<Event>) {
        let dir = TempDir::new("undo");
        fs::create_dir(dir.join("box")).unwrap();
        fs::write(dir.join("a.rs"), "a").unwrap();
        let (mut app, events) = crate::app::tests::headless();
        app.tree = Tree::new(dir.to_path_buf());
        let entry = |name: &str, dir| Entry {
            name: name.into(),
            dir,
        };
        app.tree
            .list(&dir, vec![entry("box", true), entry("a.rs", false)]);
        app.tabs
            .push(Editor::new(Buffer::open(&dir.join("a.rs")).unwrap()));

        (dir, app, events)
    }

    /// Принимает события работы с диском до итога действия, отмены или повтора.
    fn settle(app: &mut App, events: &Receiver<Event>) {
        let wait = std::time::Duration::from_secs(20);
        while let Ok(event) = events.recv_timeout(wait) {
            if let Event::Filed(Ok(filed)) = event {
                let last = !matches!(filed, Filed::Checked(_));
                app.filed(filed);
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
        let (dir, mut app, events) = project();
        app.ask_create(false);
        app.find
            .prompt
            .as_mut()
            .unwrap()
            .field
            .set("new/b.rs".into());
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
