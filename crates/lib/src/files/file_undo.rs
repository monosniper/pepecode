//! Шаги отмены действий с файлами на диске: перенос, копирование, переименование, создание,
//! удаление в корзину.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::files::{Trash, file_moves::Transfer};
use crate::infra::util::name;
use crate::text::{Phrase, UiText};

/// Что сделано с файлом или каталогом на диске.
#[derive(Debug)]
pub enum FileOpResult {
    /// Создан файл или каталог (`true`); шаги отмены.
    Created(PathBuf, bool, Vec<UndoStep>),
    /// Места назначения переноса или копирования проверены.
    DestinationsChecked(Transfer),
    /// Перенесено или скопировано (`copy`): пары прежнего и нового пути, отказы.
    Transferred {
        copy: bool,
        pairs: Vec<(PathBuf, PathBuf)>,
        failed: Vec<String>,
        undo: Vec<UndoStep>,
    },
    /// Убран в корзину; шаги отмены.
    Trashed(PathBuf, Vec<UndoStep>),
    /// Отмена или повтор сделаны.
    Undone(UndoOutcome),
}

/// Отпечаток файла или папки со всем содержимым: последняя правка, число путей, байты.
pub type Fingerprint = (SystemTime, u64, u64);

/// Шаг на диске; сделанный, он даёт обратный себе шаг.
#[derive(Clone, Debug, PartialEq)]
pub enum UndoStep {
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    /// Убрать в корзину, если отпечаток пути всё ещё `mark`.
    Trash {
        path: PathBuf,
        mark: Option<Fingerprint>,
    },
    /// Вернуть из корзины (`id` - метка в ней) на место `path`.
    Restore {
        path: PathBuf,
        id: std::ffi::OsString,
    },
}

/// Итог отмены (`is_undo`) или повтора: сделанное для дерева и вкладок, обратные шаги, несделанные
/// шаги и отказ.
#[derive(Debug)]
pub struct UndoOutcome {
    pub what: String,
    pub is_undo: bool,
    pub effects: Vec<FileOpResult>,
    pub inverse: Vec<UndoStep>,
    pub remaining: Vec<UndoStep>,
    pub failed: Option<String>,
}

/// Одно действие: как оно называется и шаги его отмены по порядку.
#[derive(Clone, Debug)]
pub struct UndoRecord {
    pub what: String,
    pub steps: Vec<UndoStep>,
}

/// История действий с файлами.
#[derive(Debug, Default)]
pub struct FileUndoHistory {
    pub undo: Vec<UndoRecord>,
    pub redo: Vec<UndoRecord>,
    /// Отмена или повтор идут на диске.
    pub busy: bool,
}

impl FileUndoHistory {
    /// Сделано новое действие `what` с шагами отмены `steps`: повторять больше нечего.
    pub fn record(&mut self, what: String, steps: Vec<UndoStep>) {
        if steps.is_empty() {
            return;
        }
        self.undo.push(UndoRecord { what, steps });
        self.redo.clear();
    }
}

/// Делает шаги записи по порядку до первого отказа.
pub fn run(record: UndoRecord, is_undo: bool, bin: &dyn Trash) -> UndoOutcome {
    let mut ran = UndoOutcome {
        what: record.what,
        is_undo,
        effects: Vec::new(),
        inverse: Vec::new(),
        remaining: Vec::new(),
        failed: None,
    };
    let mut steps = record.steps.into_iter();
    for step in steps.by_ref() {
        match run_step(&step, bin) {
            Ok((effect, inverse)) => {
                ran.effects.push(effect);
                ran.inverse.splice(0..0, inverse);
            }
            Err(reason) => {
                ran.failed = Some(reason);
                ran.remaining.push(step);
                break;
            }
        }
    }
    ran.remaining.extend(steps);

    ran
}

/// Делает шаг: что сделано для дерева и вкладок и обратный шаг. Путь, изменённый или занятый
/// с тех пор, не трогается.
fn run_step(step: &UndoStep, bin: &dyn Trash) -> Result<(FileOpResult, Option<UndoStep>), String> {
    let exists = |path: &Path| path.symlink_metadata().is_ok();
    match step {
        UndoStep::Move { from, to } => {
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
            let inverse = UndoStep::Move {
                from: to.clone(),
                to: from.clone(),
            };

            Ok((effect, Some(inverse)))
        }
        UndoStep::Trash { path, mark: was } => {
            if !exists(path) {
                return Err(Phrase::Gone(&name(path)).to_string());
            }
            if fingerprint(path) != *was {
                return Err(Phrase::ChangedSince(&name(path)).to_string());
            }
            let id = bin.trash(path)?;
            let inverse = id.map(|id| UndoStep::Restore {
                path: path.clone(),
                id,
            });

            Ok((FileOpResult::Trashed(path.clone(), Vec::new()), inverse))
        }
        UndoStep::Restore { path, id } => {
            if exists(path) {
                return Err(Phrase::PlaceTaken(&name(path)).to_string());
            }
            bin.restore(id)
                .map_err(|_| Phrase::NotInTrash(&name(path)).to_string())?;
            let inverse = UndoStep::Trash {
                path: path.clone(),
                mark: fingerprint(path),
            };

            Ok((
                FileOpResult::Created(path.clone(), path.is_dir(), Vec::new()),
                Some(inverse),
            ))
        }
    }
}

/// Отпечаток `path` со всем содержимым; ссылки не раскрываются.
pub fn fingerprint(path: &Path) -> Option<Fingerprint> {
    let meta = path.symlink_metadata().ok()?;
    let mut sum = (meta.modified().ok()?, 1, meta.len());
    if meta.is_dir() {
        for entry in fs::read_dir(path).ok()? {
            let (time, count, bytes) = fingerprint(&entry.ok()?.path())?;
            sum = (sum.0.max(time), sum.1 + count, sum.2 + bytes);
        }
    }

    Some(sum)
}

/// Название действия над парами путей для строки статуса.
pub fn describe(act: UiText, pairs: &[(PathBuf, PathBuf)]) -> String {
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
    use crate::{files::SystemTrash, infra::util::TempDir};

    #[test]
    fn run_keeps_the_steps_after_a_refusal() {
        let dir = TempDir::new("undo-run");
        fs::write(dir.join("a"), "a").unwrap();
        let step = |from: &str, to: &str| UndoStep::Move {
            from: dir.join(from),
            to: dir.join(to),
        };
        let record = UndoRecord {
            what: "перенос".into(),
            steps: vec![step("a", "b"), step("x", "y"), step("b", "c")],
        };
        let ran = run(record, true, &SystemTrash);
        assert!(dir.join("b").exists());
        assert_eq!(ran.inverse, vec![step("b", "a")]);
        assert_eq!(ran.remaining, vec![step("x", "y"), step("b", "c")]);
        assert_eq!(ran.failed.as_deref(), Some("x уже не на месте"));
    }
}
