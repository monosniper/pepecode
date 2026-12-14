//! Отмена и повтор действий с файлами в дереве: перенос, копирование, переименование, создание,
//! удаление в корзину. История - на сеанс; шаги идут на диске в фоне, вкладки и дерево следуют
//! за ними тем же путём, что и за самим действием (`FileOpsMsg::Done`).

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::files::file_ops::msg::{FileOpResult, Mark, Step, UndoOutcome};
use crate::infra::util::name;
use crate::text::{Phrase, Text};

/// Одно действие: как оно называется и шаги его отмены по порядку.
#[derive(Debug)]
pub(crate) struct Record {
    pub(super) what: String,
    pub(super) steps: Vec<Step>,
}

/// История действий с файлами.
#[derive(Debug, Default)]
pub(crate) struct History {
    pub(super) undo: Vec<Record>,
    pub(super) redo: Vec<Record>,
    /// Отмена или повтор идут на диске.
    pub(super) busy: bool,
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

/// Делает шаги записи по порядку до первого отказа.
pub(crate) fn run(record: Record, back: bool) -> UndoOutcome {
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
pub(crate) fn take(step: &Step) -> Result<(FileOpResult, Option<Step>), String> {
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
            let id = crate::platform::trash(path)?;
            let inverse = id.map(|id| Step::Restore {
                path: path.clone(),
                id,
            });

            Ok((FileOpResult::Trashed(path.clone(), Vec::new()), inverse))
        }
        Step::Restore { path, id } => {
            if exists(path) {
                return Err(Phrase::PlaceTaken(&name(path)).to_string());
            }
            crate::platform::restore(id)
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
    use crate::app::App;
    use crate::app::Event;
    use crate::app::tests::files_done as settle;
    use crate::chrome::popup::msg::PopupMsg;
    use crate::editor::texts::msg::TextsMsg;
    use crate::files::file_ops::msg::FileOpsMsg;
    use crate::infra::util::{TempDir, machine_trash};
    use pepe_core::{Buffer, Command, Editor, Entry};
    use pepe_ui::keys::Act;
    use std::sync::mpsc::Receiver;

    /// Проект во временной папке: папка `box/` и файл `a.rs`, открытый во вкладке.
    fn project() -> (TempDir, App, Receiver<Event>) {
        let dir = TempDir::new("undo");
        fs::create_dir(dir.join("box")).unwrap();
        fs::write(dir.join("a.rs"), "a").unwrap();
        let (mut app, events) = crate::app::tests::headless();
        crate::app::tests::open_project(&mut app, dir.to_path_buf());
        let entry = |name: &str, dir| Entry {
            name: name.into(),
            dir,
        };
        crate::app::tests::listed(
            &mut app,
            &dir,
            vec![entry("box", true), entry("a.rs", false)],
        );
        crate::app::tests::add_tab(
            &mut app,
            Editor::new(Buffer::open(&dir.join("a.rs")).unwrap()),
        );

        (dir, app, events)
    }

    fn file_ops(app: &App) -> &crate::files::file_ops::FileOps {
        crate::app::component::Has::part(&app.parts)
    }

    /// Ctrl+Z (`back`) или Ctrl+Shift+Z в дереве.
    fn undo(app: &mut App, back: bool) {
        app.send(FileOpsMsg::Undo { back });
    }

    #[test]
    fn undone_move_brings_the_file_and_its_tab_back_and_redo_moves_again() {
        let (dir, mut app, events) = project();
        let (home, moved) = (dir.join("a.rs"), dir.join("box/a.rs"));
        app.send(FileOpsMsg::Transfer {
            paths: vec![home.clone()],
            dir: dir.join("box"),
            copy: false,
        });
        settle(&mut app, &events);
        assert_eq!(crate::app::tests::tab(&app, 0).buffer().path(), moved);
        undo(&mut app, true);
        settle(&mut app, &events);
        assert!(home.exists() && !moved.exists());
        assert_eq!(crate::app::tests::tab(&app, 0).buffer().path(), home);
        assert_eq!(
            crate::app::tests::notice(&app),
            Some("отменено: перенос a.rs")
        );
        undo(&mut app, false);
        settle(&mut app, &events);
        assert!(moved.exists());
        assert_eq!(crate::app::tests::tab(&app, 0).buffer().path(), moved);
        // Место занято с тех пор: отмена не делается, запись остаётся.
        fs::write(&home, "new").unwrap();
        undo(&mut app, true);
        settle(&mut app, &events);
        assert!(moved.exists());
        assert_eq!(fs::read_to_string(&home).unwrap(), "new");
        assert_eq!(file_ops(&app).history.undo.len(), 1);
        undo(&mut app, false);
        assert_eq!(
            crate::app::tests::notice(&app),
            Some("в дереве повторять нечего")
        );
    }

    #[test]
    fn undone_copy_goes_to_the_trash_unless_changed_and_redo_brings_it_back() {
        if !machine_trash() {
            return;
        }
        let (dir, mut app, events) = project();
        app.send(FileOpsMsg::Transfer {
            paths: vec![dir.join("a.rs")],
            dir: dir.join("box"),
            copy: true,
        });
        settle(&mut app, &events);
        let copy = dir.join("box/a.rs");
        assert!(copy.exists());
        let record = &file_ops(&app).history.undo[0];
        assert!(matches!(&record.steps[..], [Step::Trash { path, .. }] if *path == copy));
        // Копия с несохранённой правкой во вкладке не убирается.
        let mut edited = Editor::new(Buffer::open(&copy).unwrap());
        edited.apply(Command::Insert("b".into()));
        crate::app::tests::add_tab(&mut app, edited);
        crate::app::tests::opened(&mut app, 1);
        undo(&mut app, true);
        assert!(copy.exists());
        app.send(TextsMsg::Drop(vec![copy.clone()]));
        undo(&mut app, true);
        settle(&mut app, &events);
        assert!(!copy.exists());
        undo(&mut app, false);
        settle(&mut app, &events);
        assert_eq!(fs::read_to_string(&copy).unwrap(), "a");
        // Изменённая с тех пор копия остаётся.
        fs::write(&copy, "changed").unwrap();
        undo(&mut app, true);
        settle(&mut app, &events);
        assert!(copy.exists());
        assert_eq!(
            crate::app::tests::notice(&app),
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
        app.send(FileOpsMsg::AskTrash {
            path: file.clone(),
            name: "a.rs".into(),
            dir: false,
        });
        app.send(PopupMsg::ModalKey(Act::ListAccept));
        settle(&mut app, &events);
        assert!(!file.exists() && app.parts.panes.is_empty());
        undo(&mut app, true);
        settle(&mut app, &events);
        assert_eq!(fs::read_to_string(&file).unwrap(), "a");
        undo(&mut app, false);
        settle(&mut app, &events);
        assert!(!file.exists());
        undo(&mut app, true);
        settle(&mut app, &events);
        assert!(file.exists());
    }

    #[test]
    fn undone_creation_removes_the_new_folders_too() {
        if !machine_trash() {
            return;
        }
        let (dir, mut app, events) = project();
        app.send(FileOpsMsg::AskCreate {
            base: dir.to_path_buf(),
            folder: false,
        });
        app.parts.prompt.type_in("new/b.rs");
        crate::app::tests::press(&mut app, "Enter");
        settle(&mut app, &events);
        assert!(dir.join("new/b.rs").exists());
        undo(&mut app, true);
        settle(&mut app, &events);
        assert!(!dir.join("new").exists());
        undo(&mut app, false);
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
