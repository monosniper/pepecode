//! Шаги отмены действий с файлами на диске: перенос, копирование, переименование, создание,
//! удаление в корзину.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::files::{Bin, file_moves::Transfer};
use crate::infra::util::name;
use crate::text::{Phrase, UiText};

/// Что сделано с файлом или каталогом на диске.
#[derive(Debug)]
pub enum FileOpResult {
    /// Создан файл или каталог (`true`); шаги отмены.
    Created(PathBuf, bool, Vec<Step>),
    /// Места назначения переноса или копирования проверены.
    DestinationsChecked(Transfer),
    /// Перенесено или скопировано (`copy`): пары прежнего и нового пути, отказы.
    Transferred {
        copy: bool,
        pairs: Vec<(PathBuf, PathBuf)>,
        failed: Vec<String>,
        undo: Vec<Step>,
    },
    /// Убран в корзину; шаги отмены.
    Trashed(PathBuf, Vec<Step>),
    /// Отмена или повтор сделаны.
    Undone(UndoOutcome),
}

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
    /// Вернуть из корзины (`id` - метка в ней) на место `path`.
    Restore {
        path: PathBuf,
        id: std::ffi::OsString,
    },
}

/// Итог отмены (`back`) или повтора: сделанное для дерева и вкладок, обратные шаги, несделанные
/// шаги и отказ.
#[derive(Debug)]
pub struct UndoOutcome {
    pub what: String,
    pub back: bool,
    pub effects: Vec<FileOpResult>,
    pub inverse: Vec<Step>,
    pub left: Vec<Step>,
    pub failed: Option<String>,
}

/// Одно действие: как оно называется и шаги его отмены по порядку.
#[derive(Clone, Debug)]
pub struct Record {
    pub what: String,
    pub steps: Vec<Step>,
}

/// История действий с файлами.
#[derive(Debug, Default)]
pub struct History {
    pub undo: Vec<Record>,
    pub redo: Vec<Record>,
    /// Отмена или повтор идут на диске.
    pub busy: bool,
}

impl History {
    /// Сделано новое действие `what` с шагами отмены `steps`: повторять больше нечего.
    pub fn record(&mut self, what: String, steps: Vec<Step>) {
        if steps.is_empty() {
            return;
        }
        self.undo.push(Record { what, steps });
        self.redo.clear();
    }
}

/// Делает шаги записи по порядку до первого отказа.
pub fn run(record: Record, back: bool, bin: &dyn Bin) -> UndoOutcome {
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
        match take(&step, bin) {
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
fn take(step: &Step, bin: &dyn Bin) -> Result<(FileOpResult, Option<Step>), String> {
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
            let id = bin.put(path)?;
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
            bin.back(id)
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
pub fn mark(path: &Path) -> Option<Mark> {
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
pub fn about(act: UiText, pairs: &[(PathBuf, PathBuf)]) -> String {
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
    use crate::{files::SystemBin, infra::util::TempDir};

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
        let ran = run(record, true, &SystemBin);
        assert!(dir.join("b").exists());
        assert_eq!(ran.inverse, vec![step("b", "a")]);
        assert_eq!(ran.left, vec![step("x", "y"), step("b", "c")]);
        assert_eq!(ran.failed.as_deref(), Some("x уже не на месте"));
    }
}
